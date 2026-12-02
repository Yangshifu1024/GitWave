# 统一 Cargo 可执行文件名

- 将应用 Cargo 包名改为 `gitwave`，让 Cargo 从 `src/main.rs` 自动生成同名可执行文件。同步 lockfile 和发行技能。
- 更新打包工作流、构建说明和 Windows 图标检查的构建产物路径。打包环节沿用已发布的安装和升级路径。
- 验证 Cargo 元数据、工作流语法、Windows 资源链接配置及安装包入口映射。
