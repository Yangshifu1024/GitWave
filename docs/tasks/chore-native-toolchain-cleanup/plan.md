# 原生工具链清理

- 移除 Spec Kit 的 Claude 技能、模板和脚本。将远端推送地址修复记录移到 [Tasks](../fix-remote-edit-empty-push-url/assessment.md)。
- 移除旧 WebView 命令错误码、仓库健康面板的翻译，以及已经失效的预览 Cargo feature。贡献指南和 PR 模板统一使用 `make check`。
- History 使用 ICU4X 和系统地区格式化日期。保留系统时区、相对时间和日期缓存，删除自定义规则表及生成器。
- 把原生安装包已有的声明和 ICU4X 授权集中到 [LICENSES.txt](../../../packaging/LICENSES.txt)。覆盖安装时，NSIS 清理旧包放入的许可文件。
- 更新[原生构建说明](../../native-build.md)、[架构](../../tech/architecture/00-overview.md)和[设计入口](../../design/00-overview.md)。

## 验证

- 运行 `make check`，验证地区格式、替代历法、相对时间临界点和中英文翻译目录。
- 对照各组件原始许可文本。解包 Linux 安装包，确认随包声明只有一份。更新 macOS 和 Windows 的安装包校验路径。
