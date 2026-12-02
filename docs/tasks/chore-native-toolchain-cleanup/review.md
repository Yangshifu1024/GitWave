# 原生工具链清理审查

审查通过。ICU4X 处理地区、日期格式与历法，回归覆盖了旧地区别名和显式 ISO 历法。History 的相对时间边界及系统时区转换继续由原有测试覆盖。

旧命令错误码没有活动调用方。Spec Kit 的三份缺陷记录逐字迁入 Tasks。合并的打包声明保留了原先分发的各项正文和 ICU4X 发布版声明。

构建说明已明确仓库路径修复需要可写档案。稳定 Windows 安装回放继续传入 `stable-bundle`。

Linux 的 `make check` 通过。使用本分支的稳定档案构建打包并解包，DEB、RPM 和 AppImage 均只含一份逐字节一致的授权声明。macOS 和 Windows 的打包配置已核对，Windows 的旧授权清理代码通过 NSIS 编译。两平台的完整原生安装包由对应的发行工作流验证。

## CI 检查名称

由 GitHub Actions 根据 `clippy-and-tests` 任务 ID 命名。任务执行时附加矩阵的平台值，同仓库 PR 跳过时只显示任务 ID。独立复核确认分支 push 和 fork PR 的三平台检查继续运行，同仓库 PR 的去重条件继续生效。GitHub 将 PR #293 的原检查名称标记为非必需，`actionlint` 和 Linux `make check` 均通过。
