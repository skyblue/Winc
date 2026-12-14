//! 全自动同步与合并工具（`cargo xtask sync`）：拉取远程、自动 rebase 特性分支、合并至 dev 并快速出包安装。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::root;

/// 解析 sync 参数并执行全自动同步流程。
pub fn run(args: &[String]) -> Result<bool, String> {
    let mut install = false;
    let mut fast = true;
    let mut branches = Vec::new();

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--install" => install = true,
            "--full" => fast = false,
            "--fast" => fast = true,
            "--branches" => {
                let val = iter
                    .next()
                    .ok_or("--branches 后面需要指定分支列表（逗号分隔）")?;
                branches.extend(
                    val.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from),
                );
            }
            other => return Err(format!("sync 命令不认识参数 {other}")),
        }
    }

    if branches.is_empty() {
        branches.push("feat/macos-project-tabs".to_string());
        branches.push("feat/copilot-inline-completion".to_string());
    }

    let root = root();
    println!("🔄 [1/5] 检查主工作区并拉取远程 dev 分支...");
    check_clean(&root)?;

    let worktrees = get_worktrees(&root)?;

    // Fetch 远程并同步 dev
    git_run(&root, &["fetch", "origin", "dev"])?;
    git_run(&root, &["checkout", "dev"])?;
    // 若本地 dev 仅有合并提交，reset 回 origin/dev 重新合并；若未偏离则 ff-only
    let is_ff = git_run(&root, &["merge", "--ff-only", "origin/dev"]).is_ok();
    if !is_ff {
        println!("   ⚡ dev 分支包含本地分支合并提交，正在对齐到 origin/dev 基线以执行干净重整...");
        git_run(&root, &["reset", "--hard", "origin/dev"])?;
    }
    println!("✅ 远程 dev 分支已同步");

    // 依次 rebase 各个特性分支
    println!("🔄 [2/5] 正在对特性分支执行 rebase dev...");
    for branch in &branches {
        let branch_dir = worktrees
            .get(branch)
            .cloned()
            .unwrap_or_else(|| root.clone());
        println!(
            "   👉 正在 Rebase: {branch} (工作区: {})",
            branch_dir.display()
        );

        if branch_dir == root {
            git_run(&root, &["checkout", branch])?;
            git_run(&root, &["rebase", "dev"])?;
            git_run(&root, &["checkout", "dev"])?;
        } else {
            git_run(&branch_dir, &["rebase", "dev"])?;
        }
    }
    println!("✅ 所有特性分支 rebase 完成");

    // 合并各分支至 dev
    println!("🔄 [3/5] 正在将各分支合并至 dev...");
    git_run(&root, &["checkout", "dev"])?;
    for branch in &branches {
        println!("   👉 合并: {branch}");
        let msg = format!("Merge branch '{branch}' into dev");
        git_run(&root, &["merge", branch, "-m", &msg])?;
    }
    println!("✅ 各特性分支已合并至 dev");

    // 快速构建应用
    println!("🔄 [4/5] 正在构建应用包 (并行快速构建 fast={fast})...");
    #[cfg(target_os = "macos")]
    {
        let (app, version) = crate::dmg::app(None, false, fast, install)?;
        println!("✅ 应用构建完成: {} (版本 {version})", app.display());
    }
    #[cfg(not(target_os = "macos"))]
    {
        crate::build_release_with_opts(&[], fast)?;
        println!("✅ 程序构建完成");
    }

    println!("🎉 [5/5] 全部同步、rebase、合并与部署流程顺利完成！");
    Ok(true)
}

fn check_clean(dir: &Path) -> Result<(), String> {
    let output = Command::new("git")
        .args(["--no-pager", "status", "--porcelain"])
        .current_dir(dir)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("无法读取 git 状态".into());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.trim().is_empty() {
        return Err("当前主仓库工作区有未提交的修改，请先提交或暂存后再运行 sync".into());
    }
    Ok(())
}

fn git_run(dir: &Path, args: &[&str]) -> Result<(), String> {
    let mut full_args = vec!["--no-pager"];
    full_args.extend(args);
    let status = Command::new("git")
        .args(&full_args)
        .current_dir(dir)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("git 命令执行失败: git {}", args.join(" ")));
    }
    Ok(())
}

fn get_worktrees(dir: &Path) -> Result<HashMap<String, PathBuf>, String> {
    let output = Command::new("git")
        .args(["--no-pager", "worktree", "list", "--porcelain"])
        .current_dir(dir)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("读取 git worktree 失败".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut map = HashMap::new();
    let mut current_path: Option<PathBuf> = None;

    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            current_path = Some(PathBuf::from(p.trim()));
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            if let Some(path) = current_path.take() {
                map.insert(b.trim().to_string(), path);
            }
        }
    }
    Ok(map)
}
