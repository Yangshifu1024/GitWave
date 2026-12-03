# 桌面迁移回放退役审查

已逐项比对移出工作树的 2,840 个路径，Git 对象与文件模式均和 `v1.1.0` 对应提交一致。归档索引可以访问原始报告、交接记录、脚本和截图。分支 CI 继续运行 Clippy、原生测试和中英文翻译校验。发行工作流继续验证原生安装包与 Windows 升级回退。

提交列表的绝对日期使用 `yyyy-MM-dd`，提交详情、复制提交信息、分支提示、Reflog 和操作记录使用 `yyyy-MM-dd HH:mm:ss`。两种格式都使用系统时区。Cargo 已移除专用于日期的 ICU 依赖。

Cargo 元数据确认 `gitwave-ui`、`gitwave-core` 和 `gitwave-release-signer` 均为 `1.1.0`。界面包显式提供 `gitwave-gpui` 可执行目标，以匹配打包、更新和 Windows 图标校验路径。

`make check` 与 `git diff --check` 通过。日期测试在 UTC、洛杉矶及加德满都时区通过，覆盖固定格式、秒精度和相对时间边界。
