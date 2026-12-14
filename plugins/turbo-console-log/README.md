# Turbo Console Log for Winc

参考 [Turbo Console Log](https://github.com/Chakroun-Anas/turbo-console-log) 的独立实现。需要 Winc 0.3.528+，且 Winc 能从 PATH 启动 Node.js（建议 22+）。在设置 → 插件 → 添加插件中安装 ZIP，允许插件运行 node。解析器随包提供，文档通过标准输入在本地处理。

在已命名的 JS、TS、JSX、TSX 文件中使用命令面板或快捷键。也支持 mjs、cjs、mts、cts。

| 快捷键 | 操作 |
| --- | --- |
| Ctrl+Alt+I | 输出选中的变量或属性路径，如 user?.name，也可从选区右键菜单调用 |
| Ctrl+Alt+O | 输出当前行声明的单个简单变量 |
| Alt+Shift+C | 注释本文档中的插件日志 |
| Alt+Shift+U | 取消注释 |
| Alt+Shift+D | 删除插件日志，包括已注释的日志 |

例如在 `const total = sum(items);` 下方生成 `console.log("🚀 cart.ts:8 ~ total:", total); // @turbo-log`。行号取插入时的源码行。支持独立成行的声明和表达式，选中 return 或 throw 中的变量时在语句前输出。属性读取可能触发 getter。批量操作识别带 🚀 和尾注 @turbo-log 的单行日志，格式化拆行后请手动检查。

## 开发

在 Winc 中选择「加载开发插件」，直接选择本目录 `plugins/turbo-console-log`，无需构建或安装 npm 依赖。运行 `winc plugin check .` 校验，`npm test` 测试，`npm run build` 生成 dist。

解析器来自 `@babel/parser@7.28.5` 的 `lib/index.js`，随附原始许可证。Winc 当前的 plugin pack 会跳过命令参数引用的脚本，请用以下命令打包。

```sh
(cd dist && zip -j ../turbo-console-log.zip plugin.json log.cjs parser.cjs LICENSE-babel.txt)
```
