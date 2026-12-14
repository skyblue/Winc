//! 行内代码补全（Ghost Text / Inline Completion）：触发、版本校验、幽灵行排版与接受。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use winc_core::{Change, EditKind, Selection, Transaction};
use winc_editor::DocumentId;
use winc_lsp::{InteractiveRequest, PositionEncoding, ServerCommand};

use super::features::{Feature, Lane, Pending};
use super::{App, ServerKey};
use crate::app::Focus;

/// 打字停顿后发起行内补全请求的防抖时间。
pub(crate) const INLINE_DEBOUNCE: Duration = Duration::from_millis(100);

/// 当前文档正在展示的幽灵建议。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InlineGhost {
    /// 适用的文档标识。
    pub(crate) doc: DocumentId,
    /// 触发时的文档版本。
    pub(crate) revision: u64,
    /// 光标字符位置。
    pub(crate) head: usize,
    /// 光标所在显示行（row）。
    pub(crate) cursor_row: usize,
    /// 替换范围起点在文档中的字符偏移；为 None 时直接插入光标处。
    pub(crate) replace_start: usize,
    /// 第一行紧随光标后的灰字。
    pub(crate) first_line: String,
    /// 光标所在行下方推开的虚拟幽灵行。
    pub(crate) ghost_lines: Vec<String>,
    /// 接受时要插入的完整建议文本。
    pub(crate) insert_text: String,
    /// 接受后可能执行的服务器命令。
    pub(crate) command: Option<ServerCommand>,
}

impl InlineGhost {
    /// 从完整建议文本拆分出首行灰字与后续虚拟行。
    pub(crate) fn from_insert_text(
        doc: DocumentId,
        revision: u64,
        head: usize,
        cursor_row: usize,
        replace_start: usize,
        text: &str,
        command: Option<ServerCommand>,
    ) -> Option<Self> {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.is_empty() {
            return None;
        }

        // 计算光标之后的幽灵展示部分：如果 replace_start <= head，把已被键入的前缀切除
        let display_suffix = if head >= replace_start {
            let prefix_len = head - replace_start;
            let char_count = normalized.chars().count();
            if prefix_len >= char_count {
                return None;
            }
            normalized.chars().skip(prefix_len).collect::<String>()
        } else {
            normalized.clone()
        };

        let mut lines = display_suffix.split('\n');
        let first_line = lines.next().unwrap_or("").to_owned();
        let ghost_lines = lines.map(ToOwned::to_owned).collect();
        Some(Self {
            doc,
            revision,
            head,
            cursor_row,
            replace_start,
            first_line,
            ghost_lines,
            insert_text: normalized,
            command,
        })
    }

    /// 用户继续键入单个字符时，尝试向前推进（Typing-through）。
    /// 若输入匹配首字符则裁剪前缀并返回 true，不匹配返回 false。
    pub(crate) fn advance_char(&mut self, ch: char, new_revision: u64) -> bool {
        if self.first_line.starts_with(ch) {
            self.first_line.remove(0);
            self.head += ch.len_utf8();
            self.revision = new_revision;
            true
        } else {
            false
        }
    }

    /// 幽灵建议是否已全部被键入。
    pub(crate) fn is_exhausted(&self) -> bool {
        self.first_line.is_empty() && self.ghost_lines.is_empty()
    }
}

/// 等待服务端返回的行内补全请求快照。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct InlinePending {
    pub(crate) request_id: winc_lsp::RequestId,
    pub(crate) doc: DocumentId,
    pub(crate) revision: u64,
    pub(crate) head: usize,
    pub(crate) cursor_row: usize,
    pub(crate) server: ServerKey,
    pub(crate) encoding: PositionEncoding,
}

/// Copilot 客户端认证与状态。
#[derive(Default, Debug, Clone)]
pub(crate) struct CopilotState {
    /// 服务端状态。
    pub(crate) status: Option<winc_lsp::CopilotStatus>,
    /// 待完成的设备授权信息。
    pub(crate) pending_sign_in: Option<winc_lsp::CopilotSignInResponse>,
}

/// 行内补全在窗口中的状态。
#[derive(Default)]
pub(crate) struct InlineState {
    /// 最近一次观察到的光标（文档 ID、版本号、字符位置）。
    pub(crate) seen: Option<(DocumentId, u64, usize)>,
    /// 下次发送查询的时间。
    pub(crate) due: Option<Instant>,
    /// 正在屏幕上展示的幽灵建议。
    pub(crate) ghost: Option<InlineGhost>,
    /// 正在等待结果的请求。
    pub(crate) pending: Option<InlinePending>,
    /// Copilot 状态与登录。
    pub(crate) copilot: CopilotState,
}

impl InlineState {
    /// 清除幽灵展示与待定请求。
    pub(crate) fn dismiss(&mut self) {
        self.ghost = None;
        self.pending = None;
        self.due = None;
    }
}

impl App {
    /// 检查并推进行内补全的定时请求。
    pub(super) fn lsp_inline_completion_tick(&mut self, now: Instant) -> Option<Instant> {
        if self.config.ai_copilot == Some(false) {
            if self.lsp.inline.ghost.is_some() {
                self.dismiss_inline_completion();
            }
            return None;
        }

        let composing = !self.preedit_at(Focus::Editor).is_empty();
        let suggest_active = self.preview.markdown.suggest.at.is_some();
        if self.focus != Focus::Editor || !self.vim_typing() || composing || suggest_active {
            if self.lsp.inline.ghost.is_some() && suggest_active {
                self.dismiss_inline_completion();
            }
            return None;
        }

        let Some((doc_id, revision, head)) = self
            .editor
            .active()
            .map(|doc| (doc.id, doc.revision, doc.selection.head))
        else {
            self.dismiss_inline_completion();
            return None;
        };

        let current_context = (doc_id, revision, head);
        let before = self.lsp.inline.seen;

        if before != Some(current_context) {
            self.lsp.inline.seen = Some(current_context);
            self.cancel_lsp(Lane::InlineCompletion);
            self.lsp.inline.pending = None;

            if let Some(ghost) = &self.lsp.inline.ghost {
                if ghost.doc != doc_id || ghost.revision != revision || ghost.head != head {
                    self.lsp.inline.ghost = None;
                    self.request_redraw();
                }
            }

            self.lsp.inline.due = Some(now + INLINE_DEBOUNCE);
            return Some(now + INLINE_DEBOUNCE);
        }

        if let Some(due) = self.lsp.inline.due {
            if now >= due {
                self.lsp.inline.due = None;
                self.request_inline_completion();
                None
            } else {
                Some(due)
            }
        } else {
            None
        }
    }

    /// 向当前文档所连接的支持 inlineCompletion 的语言服务器（如 copilot-language-server）发起请求。
    pub(super) fn request_inline_completion(&mut self) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let head = doc.selection.head;
        let tab_width = self.editor.active_tab_width();

        self.request_lsp(Feature::InlineCompletion, move |doc, caps| {
            if !caps.interactive.inline_completion {
                return None;
            }
            let rope = doc.text().rope()?;
            let position = caps.encoding.position(rope, head)?;
            Some(winc_lsp::Request::Interactive(
                InteractiveRequest::InlineCompletion(winc_lsp::InlineCompletionQuery {
                    position,
                    trigger_kind: 2, // 2 = Automatic
                    tab_size: tab_width,
                    insert_spaces: true,
                }),
            ))
        });
    }

    /// 收到服务端的行内补全应答。
    pub(super) fn lsp_inline_completion_result(
        &mut self,
        pending: Pending,
        encoding: PositionEncoding,
        items: Vec<winc_lsp::InlineCompletionItem>,
    ) {
        let Some(doc) = self.editor.active() else {
            return;
        };

        // 核心安全校验：必须完全匹配当前文档 ID、版本号以及光标位置！
        if doc.id != pending.doc
            || doc.revision != pending.revision
            || doc.selection.head != pending.selection.head
        {
            return;
        }

        let Some(first) = items.into_iter().next() else {
            self.dismiss_inline_completion();
            return;
        };

        if first.insert_text.is_empty() {
            self.dismiss_inline_completion();
            return;
        }

        let head = pending.selection.head;
        let rope = doc.text().rope();
        let replace_start = first
            .range
            .and_then(|r| rope.and_then(|t| encoding.char_range(t, r)))
            .map(|r| r.start)
            .unwrap_or(head);

        let line = rope.map(|r| r.char_to_line(head)).unwrap_or(0);
        let cursor_row = doc.row_of(line);
        if let Some(ghost) = InlineGhost::from_insert_text(
            doc.id,
            doc.revision,
            head,
            cursor_row,
            replace_start,
            &first.insert_text,
            first.command,
        ) {
            self.lsp.inline.ghost = Some(ghost);
            self.request_redraw();
        }
    }

    /// 用户在光标处输入字符时调用：若字符匹配幽灵文本前缀，则吃掉首字符（Typing-through）。
    pub(in crate::app) fn advance_inline_completion_char(&mut self, ch: char) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(ghost) = self.lsp.inline.ghost.as_mut() else {
            return false;
        };
        if ghost.doc == doc.id {
            if ghost.advance_char(ch, doc.revision) {
                if ghost.is_exhausted() {
                    self.lsp.inline.ghost = None;
                }
                self.request_redraw();
                return true;
            } else {
                self.dismiss_inline_completion();
            }
        }
        false
    }

    /// 按 Tab 键接受当前行内补全建议：将完整文本插入文档，并执行附带命令。
    pub(in crate::app) fn accept_inline_completion(&mut self) -> bool {
        let Some(ghost) = self.lsp.inline.ghost.take() else {
            return false;
        };
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        if doc.id != ghost.doc || doc.revision != ghost.revision || doc.selection.head != ghost.head
        {
            return false;
        }

        let replace_start = ghost.replace_start;
        let head = ghost.head;
        let removed_text = doc
            .text()
            .rope()
            .map(|r| r.slice(replace_start..head).to_string())
            .unwrap_or_default();

        let changes = vec![Change {
            start: replace_start,
            removed: removed_text,
            inserted: ghost.insert_text.clone(),
        }];
        let target = replace_start + ghost.insert_text.chars().count();
        let after = Selection::point(target);
        doc.apply(Transaction::new(
            changes,
            doc.selection,
            after,
            EditKind::Other,
        ));

        // 如果附带命令，向语言服务器执行该命令（用于 Copilot 遥测）
        if let Some(command) = ghost.command {
            let key =
                self.lsp_find(|k, caps| caps.interactive.inline_completion.then_some(k.clone()));
            if let Some(key) = key {
                let owner = self.lsp_owner();
                let hub = self.lsp_hub();
                let mut hub = hub.borrow_mut();
                if let Some(session) = self.lsp.sessions.get(&key) {
                    if let Some(sent) = session.documents.values().next() {
                        let request =
                            winc_lsp::Request::Interactive(InteractiveRequest::Execute(command));
                        hub.request(&key, owner, sent.uri.clone(), sent.revision, request);
                    }
                }
            }
        }

        self.relayout();
        self.request_redraw();
        true
    }

    /// 取消行内补全。
    pub(in crate::app) fn dismiss_inline_completion(&mut self) {
        if self.lsp.inline.ghost.is_some() {
            self.request_redraw();
        }
        self.lsp.inline.dismiss();
        self.cancel_lsp(Lane::InlineCompletion);
    }

    /// 向 Copilot 发起登录请求（Device Flow）。
    pub(in crate::app) fn copilot_sign_in(&mut self) {
        // 先尝试通过当前文档已关联的服务器发送
        let sent = self.request_lsp(Feature::CopilotSignIn, |_doc, caps| {
            if !caps.interactive.inline_completion {
                return None;
            }
            Some(winc_lsp::Request::Interactive(
                InteractiveRequest::CopilotSignIn,
            ))
        });
        if sent {
            return;
        }

        // 若当前未关联支持 inlineCompletion 的服务，尝试从运行中的会话中直接定位 Copilot 服务器
        let owner = self.lsp_owner();
        let hub = self.lsp_hub();
        let mut hub = hub.borrow_mut();
        let direct_key = hub.servers().find_map(|(k, s)| {
            (s.live()
                && s.caps
                    .as_ref()
                    .is_some_and(|c| c.interactive.inline_completion))
            .then(|| (*k).clone())
        });

        if let Some(key) = direct_key {
            let session = self.lsp.sessions.get(&key);
            let uri = session
                .and_then(|s| s.documents.values().next().map(|d| d.uri.clone()))
                .unwrap_or_else(|| "file:///copilot".to_string());
            let request = winc_lsp::Request::Interactive(InteractiveRequest::CopilotSignIn);
            hub.request(&key, owner, uri, 0, request);
            return;
        }

        // 若进程未运行，检查系统中是否存在 copilot-language-server 并自动触发启动
        let shell = self.format.formatter.shell().clone();
        if let Some(copilot_bin) = shell.find(winc_lsp::COPILOT_SERVER) {
            let root = self
                .editor
                .root()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("/"));
            let options = Some(
                r#"{"editorInfo":{"name":"winc","version":"0.3.528"},"editorPluginInfo":{"name":"winc-copilot","version":"0.1.0"}}"#.to_string()
            );
            let key = ServerKey {
                root: root.clone(),
                program: copilot_bin,
                args: vec![std::ffi::OsString::from("--stdio")],
                options,
                user_options: None,
                overrides: Vec::new(),
                plugin_env: false,
                project: None,
                env: Vec::new(),
            };
            drop(hub);
            // 自动开启 LSP 模块并启动 Copilot 会话
            if self.config.lsp_enabled != Some(true) {
                self.config.lsp_enabled = Some(true);
            }
            let active_id = self.editor.active().map(|d| d.id);
            self.start_lsp(key, active_id);
            self.notify(
                crate::app::NoticeKind::Info,
                "正在启动 GitHub Copilot 语言服务，请稍候片刻再次点击登录...",
            );
            return;
        }

        self.notify(
            crate::app::NoticeKind::Warning,
            "未找到支持 Copilot 的语言服务器（请确保已安装 copilot-language-server）",
        );
    }

    /// 向 Copilot 发起登出。
    pub(in crate::app) fn copilot_sign_out(&mut self) {
        let sent = self.request_lsp(Feature::CopilotSignOut, |_doc, caps| {
            if !caps.interactive.inline_completion {
                return None;
            }
            Some(winc_lsp::Request::Interactive(
                InteractiveRequest::CopilotSignOut,
            ))
        });
        if !sent {
            self.notify(
                crate::app::NoticeKind::Warning,
                "未找到支持 Copilot 的语言服务器",
            );
        }
        self.lsp.inline.copilot.status = None;
        self.lsp.inline.copilot.pending_sign_in = None;
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inline_ghost_split() {
        let ghost = InlineGhost::from_insert_text(
            DocumentId(1),
            10,
            50,
            5,
            50,
            "first_suffix\n    second_line\n    third_line",
            None,
        )
        .unwrap();

        assert_eq!(ghost.first_line, "first_suffix");
        assert_eq!(ghost.ghost_lines, vec!["    second_line", "    third_line"]);
        assert_eq!(ghost.ghost_lines.len(), 2);
    }

    #[test]
    fn test_inline_ghost_advance_char() {
        let mut ghost =
            InlineGhost::from_insert_text(DocumentId(1), 10, 50, 5, 50, "abc\nxyz", None).unwrap();

        assert!(ghost.advance_char('a', 11));
        assert_eq!(ghost.first_line, "bc");
        assert_eq!(ghost.head, 51);
        assert_eq!(ghost.revision, 11);

        assert!(!ghost.advance_char('z', 12));
        assert_eq!(ghost.first_line, "bc");
    }

    #[test]
    fn test_inline_ghost_crlf_normalization() {
        let ghost =
            InlineGhost::from_insert_text(DocumentId(2), 1, 0, 0, 0, "line1\r\nline2\rline3", None)
                .unwrap();

        assert_eq!(ghost.first_line, "line1");
        assert_eq!(ghost.ghost_lines, vec!["line2", "line3"]);
        assert_eq!(ghost.insert_text, "line1\nline2\nline3");
    }

    #[test]
    fn test_inline_ghost_exhausted() {
        let mut ghost =
            InlineGhost::from_insert_text(DocumentId(3), 1, 0, 0, 0, "hi", None).unwrap();

        assert!(!ghost.is_exhausted());
        assert!(ghost.advance_char('h', 2));
        assert!(!ghost.is_exhausted());
        assert!(ghost.advance_char('i', 3));
        assert!(ghost.is_exhausted());
    }

    #[test]
    fn test_inline_state_dismiss() {
        let mut state = InlineState::default();
        state.ghost = InlineGhost::from_insert_text(DocumentId(1), 1, 0, 0, 0, "foo", None);
        state.due = Some(Instant::now());
        assert!(state.ghost.is_some());
        assert!(state.due.is_some());

        state.dismiss();
        assert!(state.ghost.is_none());
        assert!(state.due.is_none());
        assert!(state.pending.is_none());
    }
}
