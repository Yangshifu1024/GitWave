# GPUI 工作台迁移交付记录

## 第一步 · 可重放的基准数据

已在 Linux 生成两套独立的测试仓库。自动测试对照固定 SHA、315 条提交的分页边界、merge 父提交、中英文 diff 和工作树状态，并验证重复使用已有目录时会保留原数据。审查发现用户的全局 Git ignore 会影响未跟踪文件，以及 Vitest 会误收集 Node 测试；两项均已修正并复测。

Linux 的 `make check` 通过，覆盖格式、lint、类型检查、4 项 Node 测试、417 项前端测试和 418 项 Rust 单测，另有 2 项既有 Rust 测试被忽略。独立的夹具回归测试通过。截图、操作回放和三端视觉一致性有各自的验收记录。[回放基线](baseline.md)

## 第三步 · 共享 Rust 核心

`src-tauri/core` 提供 domain、application、infrastructure 和原有 SQLite migrations。Tauri 入口继续导出原来的模块路径。Cargo 默认成员同时覆盖桌面包和 core；运行 `cargo tree -p gitwave-core` 可核查独立核心的运行时依赖。审查核对了三种平台的凭证存储、Git HTTPS、macOS 窗口依赖，以及版本脚本和 SQL 内容。实编译发现 Tauri 的宏直接使用 serde_json，已在桌面包保留该依赖。

Linux 全量 `make check` 通过。Rust 分别运行桌面包 6 项和 core 412 项，共 418 项通过、2 项既有忽略，前端 417 项通过。macOS 和 Windows 的检查在本步骤限于依赖图。

## 第四步 · GPUI Kit 原生读操作

独立入口从 SQLite 副本读取 Workspace，以仓库为单位持有视图和分页状态。Git 读取在后台运行。可浏览 300 行一页的 History，在目录树选择文件，查看统一或并排 diff。图线和文本差异由 GPUI 绘制，两个列表都只渲染可见行。

Linux X11 原生窗口用相同的 Atlas 和 Beacon 夹具验证了第 315 条提交、库间隔离、默认选中 `docs/greeting.txt`、中文词内高亮和切换 diff 模式。手动选 README.md 并切到 Beacon 再返回时，Atlas 保留原文件和并排模式。只读数据库回归验证了缺失路径不会新建文件，写入尝试会被拒绝。审查发现并修正同 SHA 的过期详情覆盖新选择、临时分页错误丢失已加载前缀，以及默认文件排序的问题。文件名的语言排序和全页面布局仍需对齐。

Linux 的新入口通过格式检查、clippy、4 项单测与实际链接构建，项目的 `make check` 通过。三平台依赖图解析通过。此次交付可用于数据通路验证，界面对照仍有标题栏、侧栏、分栏、菜单、状态栏、主题字体和交互差异。三端基准与候选实机结果分别记录。[运行方法](../../native-build.md)

## 第五步 · History 与文件分隔条

Linux 1200 × 800 客户区对照了两根 5px 分隔条。鼠标按下后只移动一次再释放，1px 微调及越过另一面板释放均生效。鼠标操作保留原键盘焦点。Tab 切换轴，方向键按 2 个百分点、Shift 按 10 个百分点调整。Home 和双击恢复默认，End 到达上限。保存 46% / 26% 后切换 Atlas、Beacon 并重启，候选窗口复现退出前的像素位置。分栏默认比例为 42% / 24%，可调范围为 22–72% / 16–48%。

同机逐点对照显示，键盘聚焦时 5 个像素均为 #0485f7，悬停时两侧为 #dbdbdd、中间 3 个像素为 #0485f7。两张图保留完整窗口以说明被测控件的位置，整页布局仍在迁移。[Tauri 键盘焦点](linux-split/tauri-keyboard-focus.png) · [GPUI 键盘焦点](linux-split/final-keyboard-focus.png)

Linux 的 make check、新入口格式、Clippy、6 项单测与构建通过。上一步提交 c229259 的三平台构建与测试全部通过。[GitHub Actions](https://github.com/Yangshifu1024/GitWave/actions/runs/46258383957)

## 第六步 · 工作台导航与只读 Changes

Linux 默认窗口的导航分隔条 x=227–231、History 分隔条 y=386–390、文件分隔条 x=463–467、状态栏顶 y=768 与 Tauri 基准一致。导航栏可隐藏和恢复，也能在两个模式中聚焦和还原 diff。工作区文件按 index 和工作树分组，按实际路径去重显示计数。Atlas 的 checklist.txt 显示两个未暂存 hunk，notes.txt 显示未跟踪正文，README.md 显示已暂存修改。Beacon 工作树为空。来回切库、切换模式或还原布局后，再次看到原先选中的文件和 diff。

工作区读取、轮询与文件 diff 绑定到 Workspace 和 repo；只轮询当前仓库。两个文件组各自保留键盘焦点与多选，支持方向键、Home / End、空格、Shift、Ctrl 或 Command。审查和桌面回放发现原生入口最初缺少组内焦点、外部工作树刷新和 History 图标；已接入两秒刷新并使用与旧版相同的 Lucide 图形。[键盘移动焦点](linux-changes/ctrl-down.png) · [外部修改后的正文](linux-changes/external-content.png) · [切到干净仓库](linux-changes/beacon-empty.png)

Linux 项目全量检查、GPUI 格式、Clippy、8 项单测和构建通过。此步骤覆盖只读导航，标题栏菜单、导航下方工具、Changes 的写入按钮和编辑器、状态栏操作历史等仍有差异。上一步 2489c76 的三端 CI 已通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46259068427)

## 第七步 · Changes 空格多选和 Tab 焦点

Linux 完整按键回放发现，Space 松开后 GPUI 会额外派发一次无修饰键的点击，覆盖按下时的多选。文件行已区分键盘与指针事件。焦点句柄直接设置 Tab 可达性，每个分组保留一个 Tab 入口。复测时点击 checklist.txt，Ctrl 或 Super 加方向键移动到 notes.txt，按放 Space 后两项保持选中，再次按放只取消 notes.txt。Tab 到暂存 README.md，Shift+Tab 回到 notes.txt。Shift 加方向键扩展范围，切库后自动更新正文。测试仓库已恢复到初始状态。[Space 松开后](linux-changes/final-space-up.png) · [Shift+Tab 返回后](linux-changes/final-tab-return.png)

## 第八步 · History 提交信息和文件树

提交头可展开多行正文，并展示短 SHA、作者、本地日期、分支与标签。悬停可读完整 SHA 和作者邮箱。文件树显示数量，可以全部展开／折叠；切库返回时恢复所选文件并展开它的父目录。系统区域决定文件名排序。Linux 的 C.UTF-8 使用与 WebKitGTK 相同的 ICU POSIX 排序，另有明确的英语与瑞典语参考样本。

在同一临时提交的 10 个文件上，两版目录顺序均为 Apple、Zoo、alpha、étude、zebra，初始均显示 Apple/entry.txt 的 diff。实测选中条从 x244 开始，高 28px，点击 x240 的嵌套行缩进区保留原选中项，x245 可选中该行。同机对照了双语正文的换行和空段、鼠标折叠、键盘全部展开、切库后的祖先目录、refs 图标和悬停提示。[Tauri 文件树](linux-inspector/tauri-default.png) · [GPUI 文件树](linux-inspector/final-default.png) · [Tauri 正文](linux-inspector/tauri-body.png) · [GPUI 正文](linux-inspector/final-body.png)

Linux 项目全量检查、GPUI 格式、Clippy、10 项单测与构建通过。尚待对齐的内容包括提交头右侧操作、系统字体和字宽，比较工具栏的缺口使文件树整体上移约 30px。中文日期格式已接入，中文系统桌面的截屏验收待补。上一提交 e4b3665 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46259795135)

## 第九步 · 提交比较与路径历史

在 History 选基点后切换提交，可比较两棵 Git tree，选择文件查看统一 diff，并按需加载较大的预览。路径历史固定 Workspace、仓库、起始提交和完整路径，沿第一父提交分页。Tauri 和 GPUI 调用同一个 Rust 用例。对同一 README 连续翻三页，两个版本均能从路径历史跳到初始 300 条之外的根提交，并在图中定位。切到 Beacon 后比较基点清除，回到 Atlas 时保留所选根提交。验证了文件切换、Esc、关闭按钮、同一提交和缺少路径时的禁用状态。

在 Linux 默认窗口选 1c83c59 为基点时，工具栏底边都在 y419，颜色均为 #dbdbdd；两个操作按钮边框均为 #cbcbcf，水平边界最大偏差 3px。模态窗口随视口居中并根据 diff 行数收高。仍可见文字宽度和关闭图标差异；基准的背景模糊需要在原生端继续实现。[Tauri 工具栏](linux-revisions/tauri-toolbar.png) · [GPUI 工具栏](linux-revisions/surface-toolbar.png) · [Tauri 比较](linux-revisions/tauri-compare-second.png) · [GPUI 比较](linux-revisions/surface-compare-second.png) · [Tauri 路径历史](linux-revisions/tauri-path-first.png) · [GPUI 路径历史](linux-revisions/surface-path-first.png)

Linux 的 make check、GPUI 格式、Clippy、10 项单测与构建通过。上一提交 f2caa6b 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46260287871)

## 第十步 · 搜索提交与中文输入

History 的搜索框沿用原有 Git 搜索用例，按消息（含正文）、作者或 SHA 查询。两端在相同数据上搜索 `bilingual` 都得到四条结果。用 Atlas 的 316 条提交分十次继续翻页，均可点击末行定位到首屏 300 条之外的根提交 a62afa6。切到 Beacon 后搜索 Atlas 为空。快速更换查询、清空、重试、Esc 和点遮罩分别独立处理。旧请求完成时校验查询代次，避免覆盖新结果。[Tauri 搜索结果](linux-search/tauri-bilingual.png) · [GPUI 搜索结果](linux-search/final-bilingual.png) · [Tauri 根提交](linux-search/tauri-root-located.png) · [GPUI 根提交](linux-search/final-root-located.png)

在 Linux X11 的两个窗口均以 Fcitx5 拼音键入 `zhengwen`，候选窗口显示“正文、征文”，确认前保持预编辑；用空格确认后，搜索“正文”均命中提交 69fd7f8。Tab 两次后按 Enter 均跳到第二条 b59c34f，显示该提交的文件与 diff。在输入框按 Enter 保留搜索结果。Linux AT-SPI 读取到了输入框、标题、各结果的 SHA 和消息，以及搜索中和空结果状态。GPUI Kit 的 dialog 根节点名称仍为空，其子 heading 有可读标题。[Tauri 预编辑](linux-search/tauri-ime-preedit.png) · [GPUI 预编辑](linux-search/final-ime-preedit.png) · [GPUI 确认候选词](linux-search/final-ime-committed.png) · [按 Enter 定位](linux-search/final-tab-enter.png) · [辅助功能树](linux-search/atspi-results.txt)

在默认 1200 × 800 窗口四条命中状态下，两端输入框焦点矩形同为 x295–904、y322–357，描边 #0485f7，底色 #f4f4f5。背景模糊、字形和圆角边缘尚有差异。

Linux 项目全量检查、GPUI 格式、Clippy、10 项单测和构建通过。上一提交 fae3114 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46260856920)

## 第十一步 · 原生等宽字体与选中字重

原生工作台随 binary 打包与 v0.12.2 锁定的 Fontsource 相同的 Roboto Mono。六组字符子集按字重合并，独立的字体族名避免加载同名系统版本。两次独立生成的字体字节相同，每个字重的 832 个码点与 WebView 来源的字形轮廓和 advance width 一致。注册完成后用于短 SHA、提交比较、文件树、diff、Changes 状态和 detached HEAD。选中文件名用 Medium，普通文件用 Regular。

在 Linux 1200 × 800 / 96 DPI 下，两版同一行中文的墨迹跨度都是 133px。十个 M 分别为 69 / 70px，七位短 SHA 分别为 46 / 44px，选中混排文件名分别为 115 / 117px。引擎的栅格化与 diff 正文位置仍有差异。🙂、🚀、👩‍💻 两版均为彩色，显式请求彩色的 ❤️、☀️、✈️ 在 GPUI Linux 仍为文本字形。回放已区分裸字符、文本变体与彩色变体。GPUI 的 Linux 渲染器会跳过缺少 ASCII m 的主字体，直接指定 Noto Color Emoji 的尝试经实测无效。[Tauri 字形](linux-font/tauri-font.png) · [GPUI 字形](linux-font/final-font.png) · [Tauri 变体](linux-font/tauri-presentation.png) · [GPUI 变体](linux-font/final-presentation.png)

Linux 的 make check、GPUI 格式、Clippy、10 项单测和构建通过。上一提交 1845e82 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46261820071)

## 第十二步 · 提交图 HEAD、选择与键盘翻页

当前 HEAD 和正在查看的提交各有独立状态。Linux 的 1200 × 800 窗口中，两端均在 x232–234 为这两行绘制 3px 的 #0485f7 描边。选中行底色为 #dfedf8，悬停时保留；普通行悬停为 #f4f4f5。重播 Tab、Enter 按下和松开时，两版均在 keydown 就更新详情。AT-SPI 的提交行名包括短 SHA、主体和作者，并单独暴露选中状态；HEAD 使用可读描述，原版的结构化 aria-current 仍待补。[Tauri 选行](linux-history-rows/tauri-selected.png) · [GPUI 选行](linux-history-rows/final-selected.png)

测试仓库中选第二行 7fc02e0，通过外部 Git 将 HEAD detach 到第三行 e9be892，第一次轮询后蓝圈和描边移至第三行，详情仍为第二行。右键第四行使详情转到 69fd7f8，恢复 main 后 HEAD 回到第一行，第四行继续选中。HEAD 和分支名来自同一份工作区状态，历史分页不会回写旧值。右键菜单的操作仍在迁移范围内。[detached HEAD 对照](linux-history-rows/live-detached.png) · [辅助功能状态](linux-history-rows/gpui-atspi-detached.txt)

Space 翻页和 Shift+Space 反向翻页均按视区高度 80% 取整。273px 视区，两端连续两次各向下 218px，再上移 218px；375px 视区的三次移动均为 300px。过程中原选中的提交及其详情保留。分别核对了滚动前后正文的像素位移。[Tauri 翻页](linux-history-rows/tauri-page-down.png) · [GPUI 翻页](linux-history-rows/final-default-down.png)

Linux 的 make check、GPUI 格式、Clippy、10 项单测和构建通过。上一提交 72be4cc 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46262472284)

## 第十三步 · History 引用徽标与全部 refs 弹窗

提交图按标签、本地分支、远端分支的顺序显示引用。同一提交上有匹配远端的本地分支显示勾选图标，保留分支名中的后续斜杠。Linux 回放中，五个原始 ref 合成四项，行内显示 a-verified 和 +3。点击未选中行的 +3，或从上一行按两次 Tab 再按 Enter，两版都打开 All refs (4)，Esc 关闭后仍选中原来的 HEAD。完整名称可供悬停查看，行内按旧版的 20 个 UTF-16 单元截断。[Tauri 行](linux-history-refs/tauri-refs.png) · [GPUI 行](linux-history-refs/final-refs.png)

1200 × 800 窗口中，两版四项弹窗均宽 480px，中央底色从 y323 到 y476。150 字的中英文引用在两版均换成三行并显示完整末尾，确切断行点仍有字形差异。原生端有 80 个标签时可拖动滚动条到最后一条。AT-SPI 可读取四个完整引用名和标题，dialog 根节点的名称尚待补。详情头和列表共用徽标绘制，列表的折叠结果按页缓存。[Tauri 弹窗](linux-history-refs/tauri-popup.png) · [GPUI 弹窗](linux-history-refs/final-popup.png) · [拖至最后一条](linux-history-refs/final-many-drag.png) · [可访问性树](linux-history-refs/final-dialog-atspi.txt)

Linux 的 make check、原生格式、Clippy、12 项单测和构建通过。行中缺少日期列使徽标整体右移约 72px，响应式列与右键操作尚待对齐。上一提交 de66d41 的三平台 CI 已通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46263006113)

## 第十四步 · History 响应式信息列

提交行按列表容器宽度显示信息。默认字号下，672px 同时显示短 SHA、作者和日期，671px 和 512px 仅显示 SHA，511px 再隐藏 SHA。日期按本机时区取日；一分钟、一小时、一天和七天切换显示单位。在 Linux 1200 × 800 的同一行，短 SHA、作者、日期第一处深色像素的横坐标，Tauri 为 937 / 1009 / 1150，GPUI 为 936 / 1009 / 1148。日期末像素都在 x1191，引用徽标左缘由约 72px 的偏差收敛到 1px。[Tauri 默认布局](linux-history-columns/tauri-default.png) · [GPUI 默认布局](linux-history-columns/gpui-default.png)

测试在隔离窗口放开最小宽度，以实际列表可视区测试四个断点。窄列右对齐裁切徽标。14 个父提交的 merge 在 511px 下横向平移到末端，两版的摘要起点均从 x269 移至 x110，右侧 main 可见。回放了 Tab、Enter、Space 和 +1，选中提交在翻页和弹窗关闭后保留。[Tauri 窄列表](linux-history-columns/tauri-511.png) · [GPUI 窄列表](linux-history-columns/gpui-511.png) · [Tauri 多泳道横移](linux-history-columns/tauri-lanes-511-pan.png) · [GPUI 多泳道横移](linux-history-columns/gpui-lanes-511-pan.png)

冻结时间后，两端的中英文相对时间阈值相同。上海时区显示 2026/11/22，洛杉矶时区用德语显示 21.11.2026。另一个德国区域样例暴露 ICU 短日期与 Web 默认纯数字日期之间的区别，2024 年 3 月 2 日分别显示为 02.03.2024 与 2.3.2024；这是后续日期格式验收的回归样例。标题和作者截断后可悬停查看全文，GPUI 的白色提示与 WebKit 黑色提示仍有差异。[Tauri 单位数日期](linux-history-columns/tauri-single-de.png) · [GPUI 单位数日期](linux-history-columns/gpui-single-de.png)

Linux 的 make check、原生格式、Clippy、13 项单测和构建通过。上一提交 5aa4753 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46263728267)

## 第十五步 · 与原版相同的公历数字日期

修复了德语单位数日期多出的前导零。构建时随原生入口打包一份基准 JavaScriptCore 的数字日期规则，运行时由 Rust 按用户区域与历法格式化。规则覆盖数字系统、区域回退、旧语言别名和显式 ISO 日期格式。基准的 1,699 个公历语言标签在 2024-03-02 这个样例下与原生结果逐项相同。取消强制公历后，1,685 项相同，14 个与波斯历选用或显示格式有关的标签仍有差异，如 ckb-IR、ps-AF、uz-AF。此结果仅涵盖该样例日期和该版本的 Linux 基准引擎。

用同一提交、冻结时间在两个真实 Linux 窗口复测，德语显示 2.3.2024，英国英语显示 02/03/2024。上海时区跨午夜显示 2024/3/3，泰语佛历显示 2/3/2567。测试使用操作系统已安装的 locale。[Tauri 德语](linux-history-dates/tauri-single-de.png) · [GPUI 德语](linux-history-dates/gpui-single-de.png) · [Tauri 泰语](linux-history-dates/tauri-single-th.png) · [GPUI 泰语](linux-history-dates/gpui-single-th.png)

Linux 的 make check、原生格式、Clippy、14 项单测和构建通过。上一提交 c467c50 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46264490358)

## 第十六步 · 系统默认历法与波斯历跨年

在 Linux 基准 WebKitGTK / JavaScriptCore 2.54.3，2024-03-02 的 1,699 个语言标签按默认历法对照，先前 14 项差异已全部修复。强制公历复测同批标签也全部一致。默认历法另测 2023-03-21、2024-03-20、2025-03-20、2025-03-21，每个日期的 1,699 个输出均相同。修正了非公历地区显式选择 ISO 时的年份，以及显式选择波斯历的纪元文字和缅甸语年份。参考引擎无法识别的历法、数字系统值回退到相应区域的默认值。

用有效的系统区域 ps_AF.UTF-8 与 Asia/Kabul 时区打开两份相同仓库。两版的 2024-03-02 均显示 AP ۱۴۰۲-۱۲-۱۲，2025-03-20 至次日依次为 AP ۱۴۰۳-۱۲-۳۰ 和 AP ۱۴۰۴-۰۱-۰۱。该系统没有 uz_AF 区域，乌兹别克语阿富汗样例仅做引擎对照。截图也显示一处布局差异：这个从右至左的环境中，GPUI 的提交摘要靠右，基准靠左。[Tauri 普什图语](linux-history-dates/tauri-ps.png) · [GPUI 普什图语](linux-history-dates/gpui-ps.png)

显式请求其他非默认历法仍有差异，例如德语佛历的年份位数。阿塞拜疆语显式指定阿拉伯数字时，基准引擎会在部分数值前插入文字。这两项和 macOS / Windows 的真实窗口对照均待验证修正。Linux 的 make check、原生格式、Clippy、14 项单测和构建通过。上一步 dd23324 的三平台检查全部通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46265066141)

## 第十七步 · 从右至左系统环境下的 History 排版

工作台正文采用主线文档的左对齐，日期仍靠右。以从右至左的字符开头的摘要与作者按主线的段落方向排版；Git 数据、提示文本、行的无障碍名称保留原文。ps_AF.UTF-8 下，五行英文、普什图语及混合摘要的起点与基准相差 0–1 px。混合摘要中的数字、英语函数名、括号及普什图语词序与原版一致。混合作者的右缘两版均在 x1090。日期的最右像素都在 x1190–1191。[Tauri 提交行](linux-history-rtl/tauri-mixed.png) · [GPUI 提交行](linux-history-rtl/gpui-mixed.png) · [Tauri 作者](linux-history-rtl/tauri-mixed-author.png) · [GPUI 作者](linux-history-rtl/gpui-mixed-author.png)

在两版的实际搜索框输入 مرحبا，从字符偏移 2 按 Left 后到 3，重新定位到 2 按 Right 后到 1。修复只改工作台正文对齐，Kit 输入框继续采用系统方向。搜索框装饰仍有差异，GPUI 将放大镜放在右侧、清除按钮放在左侧，主线正好相反。[Tauri 搜索框](linux-history-rtl/tauri-search-input.png) · [GPUI 搜索框](linux-history-rtl/gpui-search-input.png)

Linux 的 make check、原生格式、Clippy、14 项单测和构建通过。上一步 600ecd2 的三平台检查全部通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46265674533)

## 第十八步 · 空数据库首次启动回放

在 Linux 两次独立启动 Tauri 和 GPUI，每个入口的两次结果逐像素相同，窗口均为 1200 × 800。原版有工作区菜单、History 侧栏、工作区选择指引和底部状态栏；原生只有空工具栏和居中的 No repository selected。此场景尚未通过视觉验收。[Tauri 首次启动](linux-startup/tauri.png) · [GPUI 首次启动](linux-startup/gpui.png)

原版产生的 SQLite 和备份均为零个 Workspace，完整性检查通过。已有 state.db 时，脚本在启动前退出，文件哈希保持一致。已有预览备份时也保留其内容。macOS 和 Windows 采用同一空数据库回放流程，分别保留实际平台截图。Windows 比较同机客户区，macOS 比较同机窗口。[回放脚本](capture-startup.py) · [桌面回放工作流](../../../.github/workflows/gpui-desktop-replay.yml)

### 第十八步实机结果

macOS 15.8.2 ARM64 的英文新用户环境已取得同机窗口。主线在标题栏嵌入工具栏，原生预览使用独立系统标题栏。原版单窗口图为 1092 × 836，预览为 1136 × 908，均含窗口装饰和阴影。两端的首屏结构与 Linux 所见的缺口相同，尺寸及标题栏差异另行保留。该记录对应 2c5ad13。[macOS 原版](macos-startup/tauri.png) · [macOS 预览](macos-startup/gpui.png) · [环境记录](macos-startup/environment.json)

首轮 Windows 基准二进制成功启动，但在 45 秒内未采到已绘制的客户区。回放增加了请求窗口重绘和可见客户区截取，运行结果以对应平台的实际截图为准。[首轮桌面回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46266511467)

## 第十九步 · 无工作区首屏

零个 Workspace 时，预览显示侧栏、中心的选择指引和底部操作记录入口。收起侧栏后，页头显示禁用的 History / Changes；Focus diff 同样禁用。在有 Workspace 的数据库中继续使用已有的工作台入口。

Linux 1200 × 800 客户区中，两版的侧栏分隔线均为 x227–231，页头为 y40–79，状态栏从 y768 开始。用同样的鼠标路径拖动，分隔线均移动到 x294–298，双击后复位。展开时 History / Changes 图标分别从 x12 / x13 开始。禁用控件点击后图像无变化，Tab 也会跳过。[Tauri 展开](linux-empty-shell/tauri-empty.png) · [GPUI 展开](linux-empty-shell/gpui-empty.png) · [Tauri 收起](linux-empty-shell/tauri-sidebar-collapsed.png) · [GPUI 收起](linux-empty-shell/gpui-sidebar-collapsed.png)

点击 Operation history、按 Esc，或 Tab 到关闭按钮再按 Enter，两版都把焦点交还到入口，Enter 可重新打开。弹窗的亮色内部在两版均为 x281–918、y349–450，空记录提示的文字色为 #85858b。复测现有双仓库工作台，Atlas 的双语 diff 与 2 个未暂存文件和 1 个已暂存文件可见，切到 Beacon 后暂存和未暂存均为 0。[Tauri 操作记录](linux-empty-shell/tauri-operation-history.png) · [GPUI 操作记录](linux-empty-shell/gpui-operation-history.png)

顶部主工具栏、模态背景模糊、关闭按钮外观和部分系统字体仍待复刻。Linux 辅助技术还有一项差异：Kit 已将三个按钮设为 disabled，键盘和鼠标符合主线；当前 AccessKit 的 AT-SPI 桥对 Button 仍暴露 Enabled / Sensitive，原版这两个标志均为 false。Linux make check、原生格式、Clippy、14 项单测及构建通过。

### macOS 与 Windows 的首次启动对照

Windows 回放已取得真实窗口。在 Windows Server 2025 的英文环境中，966d2ac 的 Tauri 客户区为 1028 × 779，GPUI 为 1024 × 768，原生只有空顶栏和单行提示。[改动前原版](windows-startup/tauri.png) · [改动前预览](windows-startup/gpui.png) · [环境记录](windows-startup/environment.json)

两平台对 5116d5d 再次从空数据库启动。Windows 的新截图中可见左侧历史／变更、文件夹与指引、中心的选择工作区说明以及底部操作记录。macOS 15.8.2 ARM64 上也可见这些元素。两平台候选的顶栏仍为空，macOS 的原生窗口还有独立的系统标题栏。[Windows 主线](windows-empty-shell/tauri.png) · [Windows GPUI](windows-empty-shell/gpui.png) · [macOS 主线](macos-empty-shell/tauri.png) · [macOS GPUI](macos-empty-shell/gpui.png)

本次记录应用启动后的默认窗口。Windows 客户区仍差 4 × 11 px，macOS 含装饰的截图仍分别为 1092 × 836 和 1136 × 908。两端均有待在相同客户区、DPI 和主题下复核的布局和字体差异。三平台已完成首次启动取证；空壳的拖动、键盘和弹窗对照目前仅在 Linux 上完成。[Windows 环境](windows-empty-shell/environment.json) · [macOS 环境](macos-empty-shell/environment.json) · [两平台真实窗口回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46267346501) · [三平台编译与测试](https://github.com/Yangshifu1024/GitWave/actions/runs/46267346552)

## 第二十步 · 工具栏的工作区选择器

在 Linux X11 的 1200 × 800 客户区，对照空库和包含 GPUI Replay、Observatory 的数据库。菜单宽 200 px。双项菜单的上下描边同在 y39、y160，描边色为 #cbcbcf、底色为 #f4f4f5。首项与次项文字顶部同在 y89、y127。当前工作区的勾与键盘焦点分开显示。[原版双项菜单](linux-workspace-menu/tauri-two-menu.png) · [预览双项菜单](linux-workspace-menu/gpui-two-menu.png) · [原版空菜单](linux-workspace-menu/tauri-empty-menu.png) · [预览空菜单](linux-workspace-menu/gpui-empty-menu.png)

鼠标移到另一行后按 Enter 会切换工作区；单击菜单外的提交只关闭菜单并把焦点交回触发按钮，原选中提交不变。键盘打开、上下循环、Home / End、Tab / Shift+Tab 保持焦点、Esc 返回触发按钮，以及空菜单禁用项均经过实机对照。搜索支持小写、重音和词间空格。Linux 逐键复测中，输入 `o` 后立即按空格，菜单保持打开；超出 1 秒后按空格则确认 Observatory。无匹配的 `z` 后紧接 `o` 可重新搜索。双项菜单中 PageUp / PageDown 可在首末项间移动。

原版 Linux 工具栏在选择器前还有应用菜单，选择器左边缘为 x287，预览为 x8。整条工具栏的位置、长菜单滚动、屏幕阅读器能否浏览弹层后方控件，以及 macOS / Windows 的菜单键鼠行为均待单独验收。Linux `make check`、原生格式、Clippy、15 项单测和构建通过。

## 第二十一步 · 未选工作区与重启恢复

用包含两个工作区、四个仓库的数据库和全新的用户配置启动。原版与预览的选择器均显示 Workspaces，仓库标签栏不出现。在 GPUI Replay 中选择 Atlas、在 Observatory 中选择 Aurora，关闭并重新启动，均回到 Observatory / Aurora；再切回 GPUI Replay，均回到 Atlas。Focus diff 下重新点击当前仓库会保留最大化，真正换库后两端均恢复常规分栏。[原版首次进入](linux-workspace-restore/tauri-fresh.png) · [预览首次进入](linux-workspace-restore/gpui-fresh.png) · [原版恢复 Aurora](linux-workspace-restore/tauri-restored-aurora.png) · [预览恢复 Aurora](linux-workspace-restore/gpui-restored-aurora.png)

预览在私有配置中按工作区和仓库 ID 保存选择，兼容过去仅存分栏比例的 layout.db。选定工作区时按顺序在后台检查它的仓库路径，切走后最多只有一个已经开始的路径检查还会运行。原选仓库失效时回退到首个可用仓库，全部失效时保留工作区、清空仓库选择。传入的 SQLite 文件与预览配置库为同一文件（含硬链接）时，偏好改存内存，回归测试比较了输入文件的完整字节。

Linux 实机还发现两处差异：在两端各自的夹具中移走上次使用的 Atlas 后，预览恢复到 Beacon，原版一度显示 Git 路径错误弹窗；所有路径失效后只放回 Beacon，再次点选当前工作区，预览立即恢复，原版当时仍需刷新。原版在无可用仓库时还有 Branches / Recovery 侧栏、缺失标记及选库指引，预览的这个状态待补齐。旧 WebView 的本地偏好导入和发行版升级回退另行验收。

在 48 个工作区的长菜单上，原版 PageDown 从第 1 项直达第 48 项，PageUp 返回第 1 项；预览现与此一致。滚至最后、关闭后用鼠标重开，两端都回到顶部。本步 Linux make check、原生格式、Clippy、17 项单测及构建通过。上一步的三平台编译与测试、macOS 和 Windows 首次启动回放已通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46268935689) · [两平台首次启动](https://github.com/Yangshifu1024/GitWave/actions/runs/46268935674)

### 第二十一步复测

Linux 最终构建在 1.49 秒内接受 21 次实际工作区切换。退出并重新打开后，最终仍选中 GPUI Replay / Beacon，History 的表头及行区域与关闭前逐像素相同。旧配置仅有 splits 表，Navigator 比例 27% 对应 x323–327；选择工作区后，已存的三个比例保持原值。输入数据库校验前后的 SHA-256 相同。macOS、Windows、Linux 构建与测试通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46269466372)

## 第二十二步 · 跨平台空工作区菜单回放

在隔离账户的真实应用窗口中依次点击 Workspaces、按 Esc、按 Enter 重开，然后对禁用项输入 Down 和 Enter。每个状态都有独立截图，菜单区域的英文 OCR 要求打开时能读到 Workspaces 和 No workspaces，关闭后空行消失。检查还对比同一应用各状态间的像素变化。两端分别记下 OCR 文本和变化像素数，基准入口的检查结果在预览入口启动之前便会保存。识别依赖 Tesseract 和英语语言数据。

Linux X11 的 v0.12.2 和 68bd276 均通过这组输入，禁用项在 Down 和 Enter 前后没有引起画面变化。macOS 与 Windows 由桌面回放工作流运行同组操作并保存真实截图。此处只覆盖英文、空工作区菜单，三端的布局和其他交互仍按场景分别验收。[回放实现](workspace_menu_replay.py) · [桌面工作流](../../../.github/workflows/gpui-desktop-replay.yml)

### 第二十二步实机回放

Windows Server 2025 在 v0.12.2 和 2264ffd 的真实窗口均完成鼠标打开、Esc 关闭、Enter 重开、禁用项不响应四项操作。关闭后两端都读不到 No workspaces，重开后均能读到。禁用项激活前后的变化像素数均为 0。[原版键盘重开](windows-empty-menu/tauri-menu-keyboard.png) · [预览键盘重开](windows-empty-menu/gpui-menu-keyboard.png) · [Windows 原始记录](windows-empty-menu/environment.json)

同次 macOS 运行保存了两端截图，但两端均未实际打开菜单。原版从非活动窗口转为活动窗口时，截图的阴影尺寸也发生变化。因此这次结果列为失败。后续回放在确认窗口已激活后采集初始状态，向前台窗口所在的系统输入流投递带点击次数的真实鼠标事件，并在按键前重新核对前台进程。[两平台首轮结果](https://github.com/Yangshifu1024/GitWave/actions/runs/46269999806)

## 第二十三步 · 已选工作区但没有可用仓库

在 1200 × 800 的 Linux X11 窗口对照零个仓库和两个仓库路径均缺失的情形。零仓库时两端的仓库栏均为 21 px，内部为纯色，没有可见文案；两个缺失仓库时均为 33 px，并显示带琥珀色圆点的标签。相应的工作台标题栏从 y61 或 y73 开始，高 40 px；填色均为 #f4f4f5。两个场景的侧栏分隔线同为 x227–231，底部状态栏同从 y768 开始。[原版零仓库](linux-no-repository/tauri-final-empty.png) · [预览零仓库](linux-no-repository/gpui-final-empty.png) · [原版路径缺失](linux-no-repository/tauri-final-missing.png) · [预览路径缺失](linux-no-repository/gpui-final-missing.png)

Branches 默认展开，Recovery 默认关闭。两组互相独立，支持点击、Enter 和 Space，隐藏并重新打开侧栏后保留展开状态。Tab 从 Branches 到 Recovery 再到侧栏分隔条；Stash、Tags 和 Worktrees 在这个状态为静态标题。五个侧栏标题的首行像素位置已对齐，中心指引和分支说明仍有约 1–3 px 字形差异。Linux 读屏树可观察到相应的命名区域出现和消失；当前 AccessKit 的 AT-SPI 桥未报告原版按钮的 expanded 状态。

两个可用仓库、一个缺失仓库、两个缺失仓库分别逐键回放。左右键、Home、End 移动焦点时，可用仓库随焦点激活；移到缺失仓库或按 Enter 时保留原选择。长昵称均截断并保留完整读屏名称；夹具中最长标签及其后的标签宽度分别同为 236 px 和 86 px。从失效标签按 Tab 时，原版还会经过一个无名称的 1 × 1 元素，预览直接进入 Branches。右键重关联和删除仓库的写操作另行迁移。Linux make check、原生格式、Clippy、17 项单测与构建通过。

最终预览构建与原版的两个缺失指示点均覆盖 x51–56 和 x137–142、y52–57，中心色均为 #f1c175。

macOS 后续回放已在两个真实窗口中取得 Enter 重开及禁用项的截图，两版都显示 Workspaces 和 No workspaces。检查程序把截图四周的黑色阴影纳入 OCR，未能识别浅灰色禁用文字，触发第二次点击，因而鼠标回放未通过。用同一批截图按实际窗口原点和比例裁出菜单内容后，两端的键盘截图都读到标题和禁用行，两端关闭状态都读不到禁用行。整组操作由更新后的工作流重新执行。[macOS 首次取得键盘菜单截图](https://github.com/Yangshifu1024/GitWave/actions/runs/46270776488)

第二十三步的 macOS、Windows、Linux 原生构建与测试均已通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46270729674)

### 三端英文空菜单回放通过

d045a4d 在 macOS 15.8.2 ARM64 实际打开了两端菜单，Esc 关闭、Enter 重开、Down 和 Enter 跳过禁用项全部通过。两端的鼠标打开与键盘重开画面在采样区域内一致，禁用项操作前后变化像素均为 0。预览仍使用独立系统标题栏，菜单相对窗口的横、纵位置不同。Windows 同次回放也通过。至此英文空菜单的这四项操作已在 macOS、Windows、Linux 三端实测。[macOS 原版](macos-empty-menu/tauri-menu-keyboard.png) · [macOS 预览](macos-empty-menu/gpui-menu-keyboard.png) · [macOS 原始记录](macos-empty-menu/environment.json) · [macOS 与 Windows 回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46271435269)

## 第二十四步 · 横向溢出的仓库标签

Linux X11 使用 16 个真实仓库。逐项标签宽度均为 224 px，内容总宽 3584 px。在 1200 × 800 窗口中，初始仅显示右箭头（x1180–1195、y48–63），滚入中段时出现左箭头。右箭头依次把偏移带到 960、1920 和上限 2384 px。在 6 项总宽 1344 px 的另一工作区，窗口由 1200 拉宽到 1500 后箭头消失，缩回 1100 后重新出现。64 px 边缘渐隐与真实渐隐截图已对照，采样点各 RGB 通道仍有最多约 3 个色阶差异。[原版向右翻页](linux-repo-overflow/tauri-page-right.png) · [预览向右翻页](linux-repo-overflow/gpui-page-right.png)

两端的 X11 竖轮一格移动 86 px、水平轮一格移动 112 px；指针停在箭头上时，竖轮同样横向滚动。鼠标点击部分可见的第 6 项会滚到 144 px 以显示右边缘，用方向键从第 5 项移到第 6 项则滚到 1120 px，使其左边缘贴窗。Home / End、快速反向按键和重启后的标签选择均已逐项对照。长列表经短列表切回时偏移为 0；两个已访问的长列表之间切换时，两端均保留偏移并按新宽度夹到上限。冷启动恢复选中第 16 项时，两端都从偏移 0 显示标签栏。[原版滚轮](linux-repo-overflow/tauri-wheel.png) · [预览滚轮](linux-repo-overflow/gpui-wheel.png)

Linux 上 Shift 加物理竖轮已对齐，Shift 加物理水平轮仍有差异：原版移动 112 px，GPUI 的 X11 后端把该事件的方向与幅度清零，标签栏收到的增量为 0。GPUI 的 AT-SPI 还把屏幕外的标签报告为 SHOWING。横向滚动动画在 Linux 回放中落点相同，中间采样位置仍受绘制时序影响。macOS、Windows 的滚轮与触控板交互待实机对照。

## 第二十五步 · 有仓库的工作区切换回放

新增一个隔离配置场景，创建 Atlas、Beacon、Aurora、Comet 四个本地 Git 仓库，各有唯一的提交主题。GPUI Replay 与 Observatory 各包含两个仓库，均预设第二个为上次使用的仓库。原版使用本次首次启动创建的测试配置，预览读取一致的 SQLite 备份。Linux 自动创建独立临时用户配置；macOS 和 Windows 在一次性的 GitHub 托管 runner 上运行。每个应用分别保存菜单截图、切换后的 History 和识别到的文字。[夹具与回放](workspace_selection_replay.py)

Linux 实机两端均通过。首次进入看到 Select a workspace；打开菜单能读到两个工作区名称。选 GPUI Replay 后读到 Beacon ready，切 Observatory 后读到 Comet ready，再选 GPUI Replay 后重新读到 Beacon ready。预览输入数据库主文件及包含已提交 WAL 内容的逻辑快照均保持原摘要。本步自动回放验证同一进程内的切换；重启恢复另见第二十一步。

第二十四步的三平台编译与测试、macOS 和 Windows 英文空菜单回放均已通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46271977471) · [空菜单回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46271976867)

macOS 15 的四仓库回放在两端完整通过。Windows 预览三次切换均通过。原版在 1028 × 779 客户区第二次切换时已经显示 Comet ready；工具栏的 Files 图标覆盖 Observatory 末字母，整词 OCR 失败，因此该次运行未执行第三次切换。对这张原始截图裁出可见的 Observator，识别成功。重跑保留菜单内完整名称、按钮可见部分和对应仓库提交的三项校验。[首次托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46272584443)

### 三端英文工作区切换通过

17bdd10 的 macOS 和 Windows 两端都走完了首次未选择工作区、选择 GPUI Replay、切换 Observatory、返回 GPUI Replay。三次均显示目标仓库独有的提交。配合 Linux 的同场景实测，三端的 Tauri 和 GPUI 共六条路径通过；三份预览输入库的文件和可见数据摘要均一致。Linux 记录中的 ceb615a 是当次所测应用的提交，后续更改均为回放脚本。1028px 的 Windows 原版显示已记录的末字母遮挡，macOS 标题栏及三端顶部工具栏和仓库导航仍有差异。本项验收仅覆盖工作区选择与仓库恢复。

| 平台 | 原版选中 Observatory | GPUI 选中 Observatory | 逐步识别与输入库摘要 |
| --- | --- | --- | --- |
| Linux X11 | [原版截图](linux-workspace-selection/tauri-observatory.png) | [预览截图](linux-workspace-selection/gpui-observatory.png) | [运行记录](linux-workspace-selection/environment.json) |
| macOS | [原版截图](macos-workspace-selection/tauri-observatory.png) | [预览截图](macos-workspace-selection/gpui-observatory.png) | [运行记录](macos-workspace-selection/environment.json) |
| Windows | [原版截图](windows-workspace-selection/tauri-observatory.png) | [预览截图](windows-workspace-selection/gpui-observatory.png) | [运行记录](windows-workspace-selection/environment.json) |

[macOS 和 Windows 全程回放及原始工件](https://github.com/Yangshifu1024/GitWave/actions/runs/46273032869)

## 第二十六步 · History 的空仓库、分页终点与错误恢复

Linux X11 在 1200 × 800 客户区实测 0、1 和 315 条提交。新建仓库显示 No commits yet，文字框上沿两版均为 y239。单条历史采用原版文案 End of history · 1 commits，页尾起于 y141、高 29px。315 条跨过 300 条的第一页，滚到底后根提交 Initialize Atlas 位于 y329，页尾位于 y357、高 29px。滚回首屏都重新看到 Review bilingual wording。空态、状态说明和页尾都能在预览的 AT-SPI 树中读到。[原版短历史](linux-history-states/tauri-short.png) · [预览短历史](linux-history-states/gpui-short.png) · [原版分页终点](linux-history-states/tauri-long-bottom.png) · [预览分页终点](linux-history-states/gpui-long-bottom.png)

历史区和提交行分别获得焦点时，默认 273px 高度下，两端的上、下键均移动 42px，PageUp / PageDown 均移动 218px，Home / End 到达偏移 0 / 8576。拉高至 409px 后，单步和单页分别为 55px 和 327px。单页滚出选中行时，原版可将焦点留在额外渲染的旧行，预览将焦点交给历史区域，两端都保留已选 SHA。对于短历史和空仓库，滚轮操作前后的列表图像相同。[原版键盘回放](linux-history-states/tauri-keyboard.txt) · [预览键盘回放](linux-history-states/gpui-keyboard.txt)

第 300 条之后临时移走同一路径的真实仓库，两端均保留前一页并显示本地化错误和 Retry。恢复目录后分别点击一次 Retry，保留滚动偏移 8127，再按 End 都可读到全部 315 条。错误条下方的列表两端同为 y136。Retry 原版命中框为 x1016、y117、32 × 16，GPUI 为 x1018、y117、30 × 15；空态字形仍有约 1–2px 差异。错误文字直接使用原版语言包，Git 路径里的字面模板字符已用单测验证。[原版错误](linux-history-states/tauri-error.png) · [预览错误](linux-history-states/gpui-error.png) · [预览恢复后](linux-history-states/gpui-after-retry-bottom.png)

快照上限和正在加载文字已接入共享语言包；本次未实测命中快照上限或短暂的加载帧。macOS、Windows 的长历史键盘、错误恢复与读屏逐项回放仍待验收。

## 第二十七步 · 活动仓库的空闲状态栏与操作记录

无活动仓库及打开仓库后的 History、Changes 现在共用底栏。使用三个独立仓库实测 main、分离 HEAD 和 238 字符分支名，状态条显示原版的分支或 (detached)。长分支在 1200 × 800 与 1024 × 768 两种尺寸下均截断，读屏保留全名。活动仓库在外部由 main 切到分离 HEAD 再返回，两版都通过轮询刷新状态；GPUI 的 Linux AT-SPI 收到两条 polite 公告，分别携带 (detached) 与 main。[原版底栏](linux-status-history/tauri-main.png) · [预览底栏](linux-status-history/gpui-main.png) · [窄窗长分支](linux-status-history/gpui-long-narrow.png) · [公告事件](linux-status-history/gpui-announcements.txt)

空操作记录弹窗支持鼠标、Enter 和 Space 打开。焦点在弹窗根时，单按 Enter 保持打开；Tab 到 Close 再按 Enter、Esc、点击关闭按钮和点击遮罩均可关闭，焦点回到操作记录。入口获得键盘焦点时保持原有尺寸与外观。原版及预览的弹窗表面为 #f4f4f5，底层空白经过遮罩后为 #9a9a9a；标题和正文均可读。两端 Close 热区都从 x879 起，纵坐标分别为 364、365。[原版弹窗](linux-status-history/tauri-modal.png) · [预览弹窗](linux-status-history/gpui-modal.png) · [原版无障碍树](linux-status-history/tauri-modal.txt) · [预览无障碍树](linux-status-history/gpui-modal.txt)

Linux 仍有字形和约 1–2px 的控件边界差。原版弹窗下面的内容经过模糊，GPUI 当前只绘制半透明遮罩。Kit 高层对话框的无障碍根为未命名的全窗口节点，标题及正文可单独读取，原版的根名称和区域为弹窗本身。非空操作记录、同步进度和取消随相应写操作迁移。本步的 macOS 与 Windows 底栏逐项交互对照待验收。

第二十六步的 macOS、Windows、Linux 原生构建与测试均已通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46273744090)

## 第二十八步 · 操作记录键盘回放

将活动仓库底栏的操作记录加入真实桌面回放。返回 Beacon 后点击入口，核对弹窗标题及空记录说明。焦点在弹窗根时按 Enter 应留在弹窗，Tab 后按 Enter 则应关闭；Space 重新打开、Esc 关闭，再按 Space 可验证焦点确实回到入口。每次关闭都同时检查中央区域不再显示弹窗文字、遮罩外的实际背景灰度恢复、底层 Beacon ready 可见，最后记录预览输入库的摘要。[回放代码](workspace_selection_replay.py)

第二十七步三平台原生构建、测试以及原有的 macOS、Windows 四仓库回放均通过。[三平台构建](https://github.com/Yangshifu1024/GitWave/actions/runs/46274596985) · [工作区回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46274596999)

Linux X11 两个实际窗口的七个状态均已通过。两端采样区域在弹窗关闭时亮度为 248，打开时为 154。两次不同键盘关闭方式之后都能用 Space 重开，最后 Esc 回到原仓库。SQLite 文件和逻辑内容摘要核验通过。

首轮 Windows 的前台窗口命中检查发现实际底栏点被遮挡，阻止了点击。macOS 的两张失败截图均仍显示工作区，未观察到弹窗打开。托管回放调整为在驱动支持时选择可容纳 1200 × 800 客户区和系统栏的显示模式；Windows 如果底栏点仍被遮挡，只调整当前测试窗口的位置并重新核验点击点。Linux 已通过的路径保持独立。[首轮托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46274961957)

Windows 调整后的实际窗口已跑完全部七态，两端亮度随打开由 248 降至 154、关闭恢复 248，并可用 Space 再开。macOS 已切到 1280 × 960，失败截图显示指针悬停在底栏按钮，两个应用都未出现弹窗。下一轮为 Quartz 配对鼠标按下/释放的事件编号，先保存鼠标结果。若底层仍处于未遮罩状态，则对目标应用焦点窗口中名称为 Operation history 的按钮执行 AXPress，再独立验证键盘路径并记录打开方式。[Windows 与 macOS 本轮记录](https://github.com/Yangshifu1024/GitWave/actions/runs/46275425772)

## 第二十九步 · Repo health 的六项本地指标

侧栏以固定的 Workspace 和 repo ID 在后台读取共享 Rust 核心的健康报告。指标和错误使用原版语言资源。第一次读取失败按 1、2、4 秒间隔重试。切换仓库收起面板，取消旧查询并保留短期结果；同仓库隐藏再展开侧栏会保留展开状态。空闲五分钟后释放该仓库的健康报告缓存。Linux 对照了正常、有变更、有合并残留、大文件边界和索引损坏的五个本地仓库。[原版 Signals](linux-repo-health/tauri-signals.png) · [GPUI Signals](linux-repo-health/gpui-signals.png)

Signals 同时显示 2 个未推送提交、无冲突残留、3 个变更文件、陈旧分支 archive-2020、大文件 payload.bin (1.5 MB)、3 个分支和 2 个标签。无上游、零变更及真实 MERGE_HEAD 均使用与原版相同的摘要优先级。文件大小为 1,048,577 和 1,048,576 字节的两个文件入榜，1,048,575 字节的文件未入榜；显示顺序、取一位小数与原版一致。[边界夹具](linux-repo-health/gpui-boundary.png) · [原版合并残留](linux-repo-health/tauri-residue.png) · [GPUI 合并残留](linux-repo-health/gpui-residue.png)

1200 × 800 的 Linux 客户区中，展开入口在两端同为 x12、y166、203 × 32；六个数值区域上沿同为 y202、223、245、267、289、310，右边缘同为 x207。左列第一、第五行首个字形像素仍差 1px。Linux 读屏可访问完整指标，但当前 GPUI AT-SPI 桥没有报告原版的 expanded 状态。索引损坏时，两端错误正文均为 x0、y166、227 × 56；在等待重试期间修好索引，留在当前仓库即可回到 Clean 并展开六项。[原版错误](linux-repo-health/tauri-error.png) · [GPUI 错误](linux-repo-health/gpui-error.png) · [重试时间线](linux-repo-health/gpui-transient-timeline.txt)

本步覆盖本地读操作。AI 的提示预览与总结按钮、合并时推低侧栏 41px 的横幅，以及 macOS 和 Windows 的健康面板实机逐项对照仍待完成。独立预览已有 19 项 Rust 测试，包括 JavaScript 文件大小舍入的回归用例。

冷实例首次失败后，切出再切回，GPUI 先显示 Measuring…，在同一仓库修复索引后自动恢复 Clean。原版的提示外观和展开后 Tab 到 AI 操作的焦点顺序仍有差别。[重新进入时](linux-repo-health/gpui-cold-remount.txt) · [自动恢复后](linux-repo-health/gpui-cold-recovery.txt)

macOS 原版通过 AXPress 打开后，已实际完成全部七态；直接点按仍只留下悬停。GPUI 查找按钮时只检查了一次辅助功能树。Kit 首次被辅助技术查询时会返回占位窗口，再异步发布控件。回放改为最多等待五秒重新获取焦点窗口及控件；同时由捕获进程持有测试显示模式，并输出点击时的显示器与窗口边界。Windows 在同轮再次通过。[原始截图与结果](https://github.com/Yangshifu1024/GitWave/actions/runs/46275871621)

Linux 原生预览另以同一进程实测缓存到期。索引损坏后短时切回，仍能看到上次的 Clean。离开仓库超过 305 秒再切回，首次画面是 Measuring…；修复索引并新增一个文件后，展开显示 Dirty files 1。清理后恢复 Clean，索引与原始副本 SHA256 一致。[单调时钟记录与二进制摘要](linux-repo-health/gpui-cache-expiry.txt) · [到期重测](linux-repo-health/gpui-expired.png) · [重测结果](linux-repo-health/gpui-recovered-details.png)

在捕获进程持有显示模式后，macOS 原版从鼠标打开到最后一次 Esc 关闭均已通过。GPUI 的鼠标打开及根焦点 Enter 已通过，Tab 后 Enter 仍显示弹窗。两端均为同一 1200 × 800 客户区。回放现保留失败之前每一步的结果，并在 macOS 单独采集 Tab 前、Tab 后和 Enter 后的系统焦点。[本轮托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46276321245)

Linux 和 Windows 的原版及原生版均以鼠标打开，七态依次通过。对照包含标题和正文消失、遮罩解除、原提交行恢复可见，以及两次键盘重新打开。两份运行中的预览均保留了输入数据库文件以及可见 SQL 内容的摘要。[Linux 完整结果](linux-operation-history/environment.json) · [Windows 完整结果](windows-operation-history/environment.json)

macOS 焦点取样中，原版依次报告名为 Operation history 的 AXGroup、Close 按钮、底栏 Operation history 按钮。原生版在 Tab 前、Tab 后以及 Enter 后仅报告 AXWindow，截图也仍有弹窗。该轮脚本漏传了 capture 返回的交互错误，导致工作流状态与截图不一致，本轮修复并用失败、提前返回、成功三种模拟结果校验。[原始运行与截图](https://github.com/Yangshifu1024/GitWave/actions/runs/46277126678)

操作历史打开后，原生版把初始焦点放在具名组上，并仅在该组内处理 Tab 和 Shift+Tab，将焦点移到唯一的 Close 按钮。初始 Enter 保持弹窗；关闭沿用 Kit 打开时保存的入口。Linux 1200 × 800 两端重新完成七态，弹窗中线的浅色内区现均为 y349–450。macOS 产品交互仍以修改后的真实窗口回放为准。

另在独立 X11 显示器用反向 Tab、再按正向 Tab、Enter 关闭、Space 重开及 Esc 回到入口逐步读取焦点。1200 × 800 客户区的实际外框为 x280–919、y348–451，两端均是 640 × 104；Kit 的 AT-SPI 弹窗根节点仍报告全窗边界。

## 第三十步 · 干净仓库的健康面板跨平台回放

在切回 Beacon 后，回放点击 Repo health 展开，分别从六行的值列读取 no upstream、None、0、none (30 days)、none (>1 MB) 和 1 / 0，再按空格收起。Linux 两端通过；预览输入数据库的文件摘要和可见内容摘要一致。[逐行结果](linux-repo-health/beacon-clean.json) · [原版展开](linux-repo-health/tauri-beacon-clean.png) · [原生版展开](linux-repo-health/gpui-beacon-clean.png)

即使健康面板检查失败，仍独立验证底栏弹窗并保留两组证据。工作流覆盖原生面板、仓库视图、共享 Git 指标计算和英文语言文件的变更。macOS 与 Windows 以各自真实窗口的回放结果单独验收。

de81d35 的 Windows 弹窗完整复跑和三平台原生构建测试通过，macOS 仍在 Tab 后 Enter 关闭处失败。托管回放专用构建可以报告导航键的派发上下文、当前焦点和动作；在失败截图保存之后额外诊断 Esc 的效果。默认构建不包含该探针。[三平台构建](https://github.com/Yangshifu1024/GitWave/actions/runs/46277678469) · [桌面回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46277678500)

Windows 两端通过逐行取值和 Space 收起。macOS 两端点击展开后，六行取值全部一致，原版通过 Space 收起，原生版仍显示明细。原生弹窗收到 Enter、Tab、Esc 时均处在正确的具名组，GPUI 的派发结果均没有匹配动作，Tab 后内部焦点仍是标题组。Linux 同一序列有匹配动作并将内部焦点移到 Close。回放现显式构造无修饰键的 Quartz 事件，并记录事件初始标志与实际送达应用的导航键修饰状态，用来区分宿主输入和产品行为。[Windows 两端](windows-repo-health/beacon-clean.json) · [托管逐步记录](https://github.com/Yangshifu1024/GitWave/actions/runs/46278212389)

在 1× 的 macOS 截图中，以工具栏起点为 y0，按灰度 <150 读取六行值列首个字形像素。Tauri 为 y206、226、247、268、289、310，原生版为 y206、226、248、270、292、313。原版相邻行按 21pt 前进，原生版此前使用 21.75pt。此次只调整 macOS 的行距；候选版本仍需用同一夹具复测六行坐标。[macOS 原版](macos-repo-health/tauri-beacon-clean.png) · [修改前原生版](macos-repo-health/gpui-beacon-clean.png)

### 操作记录七态、干净仓库六项指标的三端结果

0171e32 的 Linux、macOS、Windows 两端均完成鼠标开窗、初始 Enter 保持、Tab 后 Enter 关闭、Space 重开、Esc 关闭、再次 Space 重开与最终 Esc 关闭。各平台预览副本的文件和 SQL 内容摘要均保持一致。[Linux 操作记录](linux-operation-history/environment.json) · [macOS 操作记录](macos-operation-history/environment.json) · [Windows 操作记录](windows-operation-history/environment.json)

三个系统的原版和原生版均以鼠标展开 Repo health，从六行各自读取与夹具一致的值，再用 Space 收起。macOS 改为 21pt 行距后，按相同阈值复测首个字形像素，六行 y206、226、247、268、289、310 全部对齐。[Linux 健康面板](linux-repo-health/beacon-clean.json) · [macOS 健康面板](macos-repo-health/beacon-clean.json) · [Windows 健康面板](windows-repo-health/beacon-clean.json) · [托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46279004009)

macOS 的合成键曾继承标志 0x20000000。两条事件边都显式清零后，GPUI 收到无修饰键，派发前后的内部焦点及动作与画面一致。应用级 AX 查询仍只返回窗口，后续回放先读取真实控件树，再并列记录控件本身的 AXFocused 和应用级 AXFocusedUIElement。完成按键诊断后，工作流恢复测试默认桌面二进制。

三端均已通过鼠标打开。今后若 macOS 需要 AXPress 才能打开，仍留存独立的键盘诊断，但鼠标验收会失败。

默认构建 698e5e6 在三平台通过编译及原生测试，两个托管平台再次完成窗口回放。macOS 实际控件树中，原生标题组初始为 AXFocused=true，Tab 后 Close 按钮也是 AXFocused=true；应用级 AXFocusedUIElement 仍返回 AXWindow。原版在相同采样点直接返回相应控件。Enter 后立即查询与关闭动画结束后的已恢复焦点应分别核对。[控件级与应用级结果](macos-operation-history/control-focus.json) · [默认构建回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46279498271)

## 第三十一步 · 用 315 条提交回放长 History

桌面回放现在直接生成原计划的 Atlas 和 Beacon，并保留 Observatory 的独立仓库。Atlas 固定 HEAD 为 b59c34f，含 315 条提交、合并节点、已暂存与未暂存的改动和一个未跟踪文件。分别运行原版和原生版后复核 refs、暂存条目、未暂存 diff、工作树状态及未跟踪文件内容，另比较预览 SQLite 副本。

Linux 两端点击首行后按 PageDown 都显示连续的 checkpoint 307–303，PageUp 回到 Review bilingual wording 和 Merge bilingual greeting。End 后可见第一页末端；重新点击图内可见提交再按 End，均显示根提交 Initialize Atlas 和 End of history · 315 commits。点击末页的 checkpoint 009 后按 Home，两端回到 HEAD，详情仍显示同一条 009 和 sequence.txt。[逐步状态与仓库摘要](linux-long-history/result.json) · [原版末页](linux-long-history/tauri-atlas-end.png) · [原生版 Home](linux-long-history/gpui-atlas-home.png)

另以连续按键检查 Linux 焦点：WebKit 将已卸载的首行移出焦点后，即使第 315 条已经加载，继续按 End 仍停在 8127px。GPUI 将焦点移到历史区域，第二次 End 可以到达 8576px。上述跨页回放在两端都显式重新点击可见行；这项焦点差异仍待对齐。

df2ec0b 的 macOS 回放出现一项原版差异：仓库实际为 315 条，Tauri 0.12.2 的页尾清晰显示 330，GPUI 显示 315 并完成 Home；两端运行后的 Git 摘要均与初始一致。原版使用已加载数组长度显示总数，这次多出的 15 条恰好是一页尾数，是否重复请求仍待证实。回放现在先记录读到的总数，继续核验末页选择与 Home，最后严格对照夹具的 315。Windows 的首次运行在建库时因 Git 拒绝 Node 的空设备路径而终止，改为夹具目录内的普通空文件隔离 Git 配置、属性和忽略规则。[原版页脚](macos-long-history/tauri-df2ec0b-end.png) · [原生版页脚](macos-long-history/gpui-df2ec0b-end.png) · [当次状态与 Git 摘要](macos-long-history/df2ec0b-footer.json) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46280757570)

Linux 原版曾在 Home 返回后让悬停提示遮住第二行 Merge bilingual greeting，详情仍然显示 checkpoint 009。本次在点击提交后把鼠标移到 History 工具栏空白处，保持键盘焦点，再发送翻页键。两端重跑均显示 315 条、返回 HEAD 并保留 checkpoint 009，Git 和预览数据库摘要均一致。[悬停遮挡](linux-long-history/tauri-home-hover.png) · [复测记录](linux-long-history/result.json)

552ff08 在 macOS 重新完成两端长 History 回放。此次原版与 GPUI 均显示 315 条，并在 Home 后保留 checkpoint 009，证实此前的 330 并非每次重现。Windows 成功生成固定夹具，GPUI 完成全程。原版首屏截图中两条提交消息都正确，OCR 把 bilingual 的 g 读成 q，首次断言因此退出。回放在这两条完整主题中容许该字形识别差异，仍核验顺序、页尾计数和 Home 后的详情。[macOS 完整回放](macos-long-history/result.json) · [Windows 原版首屏](windows-long-history/tauri-552ff08-atlas-head-failure.png) · [Windows 当次记录](windows-long-history/552ff08-result.json) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46281484179)

e2ec32f 的 Windows 和 macOS 托管回放均通过。两平台原版与 GPUI 都可越过第 300 条、读到根提交和 315 的总数，Home 回到顶部时详情继续显示 checkpoint 009。两端 Git 摘要和供预览读取的 catalog 摘要保持一致。原版偶发的 330 和 Linux 连续翻页时的焦点差异仍有各自记录。[Windows 结果](windows-long-history/result.json) · [macOS 结果](macos-long-history/result.json) · [两平台托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46282299566)

8f33cc8 的 macOS 工作区回放再次读到原版 History 页尾显示 330 条。托管截图中也能看到 330，回放仍按 315 条的夹具基准判定失败。[失败作业与截图制品](https://github.com/Yangshifu1024/GitWave/actions/runs/46294313237/job/141444706072)

## 第三十二步 · Changes 的文件级 Stage / Unstage

文件左侧状态图标处理单个文件，分组标题的 Stage / Unstage 处理已标记的路径，Stage All / Unstage All 处理当前分组。按钮调用与桌面原版相同的 Rust 用例，传入发起时的 Workspace、仓库 ID 和路径。原生版按仓库依次执行待办写入，写后重读状态、当前 diff 和健康指标。操作历史在整个会话保留最近 200 条，并显示发起时的仓库与成功或失败结果。

在两套独立的 Linux Atlas 夹具完成七项写入。逐项比对 index 条目与 blob、porcelain、三个文件的字节及 HEAD。两端先取消 README 暂存，再用多选暂存 checklist 和 notes，用行图标暂存 README，然后取消多选项、全组暂存、全组取消和行图标恢复初态。另以测试专用 index.lock 验证失败弹窗、初始 Enter 保持、Tab 后 Enter 关闭、切到干净 Beacon、切回 Atlas 解锁重试并恢复。最终两端都记录 9 条成功和 1 条失败，预览 SQLite 副本和 Git 初始状态通过摘要复核。[索引与错误结果](linux-index-edits/result.json) · [原版暂存结果](linux-index-edits/tauri-stage-all.png) · [原生暂存结果](linux-index-edits/gpui-stage-all.png) · [原版操作历史](linux-index-edits/tauri-failure-and-retry-log.png) · [原生操作历史](linux-index-edits/gpui-failure-and-retry-log.png)

当前 Changes 仍缺少提交编辑区与 More 菜单，导致 Staged 分组的纵向位置及 Stage All 的横向位置与原版不同。错误弹窗已对齐文本和宽度，关闭按钮和背景模糊仍有差异。文件级动作的 macOS、Windows 窗口回放，以及写入仍在执行时切库的受控时序验证待补。

5418ed5 已通过 Linux、macOS、Windows 的 GPUI 格式、Clippy、19 项原生测试和构建，macOS 与 Windows 也重新完成工作区、操作历史、仓库健康和长 History 回放。[原生三端检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46283118988) · [既有桌面场景复验](https://github.com/Yangshifu1024/GitWave/actions/runs/46283119081)

### 文件暂存的独立桌面回放

`capture-startup.py --index-edit` 为原版和预览分别生成数据库和同内容的 Atlas、Beacon，逐步验证三种文件级入口。回放在每步复核 Git index 的 blob、HEAD、工作树文件和分组可见计数，最后对照七条操作历史的仓库、动作顺序和成功状态。托管工作流分别跑工作区场景和文件暂存场景。

Linux 在两套独立夹具上通过自动回放，按 Shift 选中 checklist 和 notes 后，原版与 GPUI 的七次 index 写入和最终状态逐项一致。工作区与长 History 场景在复用坐标转换后也通过 Linux 复测。

4c6a20e 的 macOS 和 Windows 文件暂存回放均通过。两端对相同 Shift 范围选择和按钮动作产生相同的 index blob、文件字节和 Git 状态，七条操作历史顺序一致，最终恢复到 README 已暂存的初态。两套工作区和长 History 作业也通过。index.lock 错误、键盘关闭和解锁重试的实机证据目前来自 Linux。[macOS 文件暂存结果](macos-index-edits/result.json) · [Windows 文件暂存结果](windows-index-edits/result.json) · [托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46283768398)

## 第三十三步 · 提交编辑区、会话草稿与普通提交

Changes 左栏加入 65% 的纵向分隔条和 Commit 编辑区。每个仓库在当前进程保留多行草稿。Commit 类型选择替换已有前缀并把光标放在新前缀后。只有存在已暂存项且消息含内容时，按钮与编辑器内的 Ctrl/Cmd+Enter 才能提交。提交固定到发起操作的 Workspace 和仓库，并与该仓库的暂存操作串行执行。成功后清理已提交的草稿，重新读取 History，并提供定位新提交的入口。

Linux 两端在 Atlas 与 Beacon 各写一份草稿，切回 Atlas 恢复原草稿。在干净 Beacon 按提交快捷键，HEAD 和工作树保持原状。引用锁场景中，点击 Commit 时报错并保留草稿和暂存项；释放锁后用 Ctrl+Shift+Enter 提交。两端生成相同的提交树 a985dbb，保留消息正文和未暂存文件，在 History 定位到新提交，操作记录各有一条失败和一条成功。预览 catalog 的文件和 SQL 摘要在测试前后一致。[Git 与交互结果](linux-commit-composer/result.json) · [原生版错误](linux-commit-composer/gpui-commit-error.png) · [原生版提交定位](linux-commit-composer/gpui-view-history.png)

两端从 feat(core) 改为 fix 后，在前缀后的光标处插入 Adjusted。分隔条拖到 y480 后内侧三行均为 y478–480；双击复位后原版为 y537–539，预览为 y536–538。提交框高度仍受 Amend 和 AI 按钮缺失影响。macOS 与 Windows 的编辑器和真实提交操作待独立窗口验收。[原版拖动](linux-commit-composer/tauri-composer-resized.png) · [预览拖动](linux-commit-composer/gpui-composer-resized.png) · [光标位置](linux-commit-composer/gpui-caret-position.png)

046b384 通过 Linux、macOS、Windows 的 21 项原生测试、Clippy 和构建。macOS、Windows 的原有工作区与文件暂存回放也通过。[三端构建](https://github.com/Yangshifu1024/GitWave/actions/runs/46285497994) · [既有窗口场景复验](https://github.com/Yangshifu1024/GitWave/actions/runs/46285498004)

`--commit-composer` 将普通提交作为独立桌面回放。测试分别在两套 Atlas 和 Beacon 验证草稿恢复、干净仓库拒绝提交、引用锁失败、解锁后的快捷键重试、提交详情选中和会话日志。Linux 两端通过，并逐项比对父提交、提交树、作者、完整消息、未改动的其他 refs、index 和剩余工作树内容。

460afaf 的普通提交在 macOS 与 Windows 完成独立窗口回放。两平台原版与预览均保留跨库草稿、在引用锁失败后保留暂存和消息、释放锁后提交相同的树，并在 History 中打开包含 README.md 的新提交详情。父提交、作者、两段消息、index、其余 refs、工作树内容以及预览 catalog 摘要均通过对照。[macOS 提交回放](macos-commit-composer/result.json) · [Windows 提交回放](windows-commit-composer/result.json) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46285983946)

## 第三十四步 · Amend 确认与提交目标保护

Changes 在当前分支有提交时提供 Amend。确认弹窗先显示改写说明，有 upstream 时显示发布历史提示。取消保留草稿，确认只预填当前 HEAD 的消息。随后用按钮或提交快捷键发起改写，允许只修改消息。原生入口提交时锁定实际 Git index 和 HEAD，再校验已经确认的分支及 OID；分支引用更新使用旧 OID 比较。Git 标记的浅克隆边界按 Git 的 amend 规则处理，其他缺失父提交的情况在移动引用前报错。

Linux 两端按 Enter 保持确认窗，按 Esc 返回原草稿。再次打开后按三次 Tab、再按 Enter 进入 Amend 模式。无新暂存项时修改消息并提交，两端均保留原作者和时间、父提交、索引及树 f7b51e5，reflog 显示 commit (amend)。有 upstream 时两端均显示相同警告。在 1200 × 800 窗口的右侧测量列，普通弹窗浅色内区均为 y305–494，有警告时均为 y280–519。背景模糊与部分字形换行仍有差异。[Git 和截图坐标](linux-amend/result.json) · [原版警告](linux-amend/tauri-amend-upstream.png) · [预览警告](linux-amend/gpui-amend-upstream.png) · [键盘确认](linux-amend/gpui-amend-tab-3.png)

Linux 自动回放在普通提交失败、重试和 History 定位后继续执行 Amend。两端完成 Esc 取消、键盘确认、无暂存项改写和 Git 结果对照，提交数保持 316。原生侧的竞争测试覆盖既有 index 锁、HEAD 锁、过期确认及 reflog。缺失父对象测试确认只有已登记的浅克隆边界会按 Git 规则视为根提交。

3e05e2c 的三平台原生构建、Clippy 和 21 项测试均通过。macOS 两端完成普通提交和无新暂存项的 Amend，得到相同的树和父节点，保留各自原作者并记录改写。Windows 的 GPUI 完成同一流程，原版在普通提交后停在定位 Amend 按钮的步骤。该窗口的原版操作按钮排成一行，截图中的 Amend 位于 x270，Linux 原版位于 x331。已扩大原版按钮的识别区并用原始截图确认读到按钮，Windows 原版的实际改写待复测。[三端构建](https://github.com/Yangshifu1024/GitWave/actions/runs/46287860949) · [macOS 改写结果](macos-amend/result.json) · [Windows 原版按钮](windows-amend/3e05e2c-tauri-amend-button-failure.png) · [托管运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46287860901)

bcd7eab 的 Windows 复测中，两端均用鼠标打开 Amend、按 Esc 取消，再用 Tab 和 Enter 确认。实际改写时没有新暂存项，两端保留相同的树、父节点和原作者，提交数均保持 316。预览 catalog 的文件和 SQL 摘要保持一致。同次运行的六项 macOS、Windows 窗口回放均通过。[Windows 改写结果](windows-amend/result.json) · [原版确认](windows-amend/tauri-amend-confirm.png) · [预览确认](windows-amend/gpui-amend-confirm.png) · [托管运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46288635931)

## 第三十五步 · 按 hunk 和按行暂存

Changes 的 diff 为当前修改文件和暂存层提供入口。窗口可应用整个 hunk，或应用一个 hunk 中勾选的行。两种入口都使用渲染该 hunk 的预览 token。写入结束后重读预览、仓库状态和 diff，本层无剩余改动时关闭窗口。

在 Linux 的两套 Atlas 夹具中，先暂存 checklist 的首个 hunk，再勾选末尾 hunk 的一条删除行和一条新增行。切换到暂存层，依次取消两处暂存。原版与预览在每一步都读到预期的 index 内容，最后恢复同一份 index 和工作树状态。HEAD 和预览 catalog 摘要保持一致。[回放结果](linux-partial-stage/result.json) · [原版选择](linux-partial-stage/tauri-last-lines-selected.png) · [预览选择](linux-partial-stage/gpui-last-lines-selected.png)

另在弹窗打开后外部修改 checklist 的一行，点旧预览的 Apply whole hunk。两端均报告预览过期，index 保持原值。点 Retry 后读到外部改动，应用新预览后仅更新首个 hunk 对应的 index 内容。两端头部引用、Git 摘要和预览 catalog 结果一致。[过期与重试结果](linux-partial-stage/stale-preview.json) · [原版重试](linux-partial-stage/tauri-stale-preview-retry.png) · [预览重试](linux-partial-stage/gpui-stale-preview-retry.png)

Linux AT-SPI 仍可将焦点移到遮罩下的 Operation history。通过该路径按 Space 后，部分暂存弹窗仍保持打开。随后从外部移除当前未暂存改动，部分暂存弹窗关闭，Changes 显示下一条未暂存文件 notes.txt。模态下的完整辅助功能焦点顺序仍待验收。[遮罩下按键](linux-partial-stage/gpui-background-activation.png) · [外部改动后](linux-partial-stage/gpui-external-invalidation.png)

Linux 1200 × 800 窗口中，弹窗宽度均为 640px。以 x909 处灰度大于 220 的连续区域测量，原版内区为 y219–580，预览为 y218–582。背景模糊、部分字形与控件字宽仍有差异。macOS、Windows 同场景的实机回放待补。[原版弹窗](linux-partial-stage/tauri-partial-open.png) · [预览弹窗](linux-partial-stage/gpui-partial-open.png)

### 部分暂存的独立桌面回放

`capture-startup.py --workspace-menu --partial-stage` 在两套独立夹具上比对六个 index 状态。回放检查整块和勾选两行暂存、逐块取消暂存及自动关闭，然后注入外部文件变更，检查旧预览失败和 Retry 后的写入。每次写入都核对 HEAD、refs、工作树文件和 Git index 摘要，并检查 Beacon 与预览 catalog。Linux 两端已完成，托管工作流增加了 macOS 和 Windows 的独立作业。

0afb904 的 macOS 和 Windows 部分暂存作业均通过。同一平台原版与原生版的六个 Git 状态逐项一致，恢复初态的 index 摘要均为 290aae8，Retry 后应用新预览的摘要均为 a7bc1d8。macOS 证据来自 macOS 15 arm64，Windows 证据来自 Windows Server 2025 托管桌面。图像保留用于后续字体、配色、焦点和窗口尺寸的比对。[macOS 结果](macos-partial-stage/result.json) · [Windows 结果](windows-partial-stage/result.json) · [托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46289971940)

41695a0 已通过 Linux、macOS、Windows 原生构建、Clippy 和 21 项原生测试。现有的六项 macOS、Windows 工作区、文件级暂存及普通提交与 Amend 回放均通过。[原生三端检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46289761669) · [既有桌面场景复验](https://github.com/Yangshifu1024/GitWave/actions/runs/46289761668)

## 第三十六步 · Changes 的 More 和丢弃确认

Unstaged 的 More 提供 Discard All 与 Discard。无选区时第二项禁用。确认框按文件数量及是否包含未跟踪文件显示对应文案。提交使用窗口打开时固定的仓库和路径，与同仓库的其他写入串行。取消后回到 More，实际写入完成后刷新当前文件列表、diff 和健康指标。

Linux 两端在独立 Atlas 夹具上验证了整组和选择项。初次 Enter 保持确认窗、Esc 取消均未改动 Git。确认未跟踪的 notes.txt 只移除该文件，确认已跟踪的 checklist 则从 index 恢复工作树内容。两端最终都只保留已暂存的 README.md，index 和 HEAD 保持原值，Beacon 与预览 catalog 摘要一致。两端操作记录均显示丢弃成功。[Git 结果](linux-discard/result.json) · [原版菜单](linux-discard/tauri-discard-menu.png) · [预览菜单](linux-discard/gpui-discard-menu.png) · [未跟踪文件确认](linux-discard/gpui-untracked-confirm.png)

Linux 的 480px 确认框以 x829 处灰度大于 220 测量，原版内区为 y305–494，预览为 y304–495。背景模糊、阴影及字形仍需比对。AT-SPI 已能识别 File actions 与两项操作。方向键会跳过禁用项，Tab 和 Shift+Tab 保持菜单焦点，Esc 返回 More。Linux 的 AccessKit 桥仍把禁用的普通菜单项报告为 ENABLED，原版报告为禁用。macOS 和 Windows 的丢弃场景以及单文件右键入口待补。[原版确认](linux-discard/tauri-discard-all-confirm.png) · [预览确认](linux-discard/gpui-discard-all-confirm.png)

482a2f4 的三个平台原生构建、Clippy、21 项测试全部通过。八项 macOS、Windows 既有窗口回放通过，它们未覆盖新 More 菜单。[三端构建](https://github.com/Yangshifu1024/GitWave/actions/runs/46291170239) · [既有场景](https://github.com/Yangshifu1024/GitWave/actions/runs/46291170230)

## 第三十七步 · 单文件菜单和 .gitignore 范围

未暂存文件的菜单提供丢弃和适用的忽略操作。重命名项不能丢弃，已跟踪文件和 `.gitignore` 不能从该菜单加忽略规则。Ignore 提供文件路径、可用的父目录和扩展名，默认选中文件路径。首次 Enter 留在弹窗，显式 Add 才写入规则。

Linux 两端的 Atlas 夹具先取消 Ignore，复核工作树与数据库保持原值，再选扩展名追加 `*.txt`。两端均保留 notes.txt 的原始字节，Changes 不再列出该文件。随后用单文件菜单确认丢弃 checklist，从 index 恢复文件。两端最终只剩暂存的 README.md 和未跟踪的 `.gitignore`，HEAD、index 和预览 catalog 摘要一致。[Git 结果](linux-file-context/result.json) · [原版菜单](linux-file-context/tauri-notes-context.png) · [预览菜单](linux-file-context/gpui-notes-context.png) · [原版 Ignore](linux-file-context/tauri-ignore-confirm.png) · [预览 Ignore](linux-file-context/gpui-ignore-confirm.png)

Linux AT-SPI 逐项核对 Shift+F10、菜单初始焦点、Tab、单选方向键和 Esc 返回源行。对当前文件从外部暂存后，两端都移除了旧菜单。操作历史弹窗打开时也清除右键菜单。在 1200 × 800 窗口中，右键菜单以 x476 处灰度大于 238 测量，两端浅色内区均为 y201–337。Ignore 弹窗以 x826 处灰度大于 220 测量，两端均为 y253–546。背景模糊和部分字形仍有差异，macOS 与 Windows 的同场景待验收。共享核心目前会跟随作为符号链接的 `.gitignore`，适用现有路径保护的限制。[工作树保护说明](../../../src-tauri/core/src/infrastructure/git/worktree_guard.rs)

`capture-startup.py --workspace-menu --file-context` 把上述场景加入独立桌面回放。它对单独的两份 Atlas 和 Beacon 发送实际右键与键盘输入，核对两次确认的 Git 副作用、仓库根规则的原始字节、工作树和预览 catalog。Linux 已跑通，工作流为 macOS 和 Windows 添加同一场景。

eaf10ee 的 macOS 15 arm64 和 Windows Server 2025 托管桌面均通过单文件场景。两端都先取消，再追加同样的 `*.txt\n`，让 notes.txt 从列表消失并保留磁盘原始字节。两端随后从 index 恢复 checklist，最终只显示暂存的 README.md 和未跟踪的 `.gitignore`。Git index、HEAD、Beacon 和预览 catalog 均通过对照。[macOS 结果](macos-file-context/result.json) · [Windows 结果](windows-file-context/result.json) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46292322829)

## 第三十八步 · Edit .gitignore

Changes 的 Edit .gitignore 使用原生多行编辑器，读取与写入固定到打开时的 Workspace 和仓库，继续使用共享规则读写用例。原生状态栏显示保存或读取错误，成功时刷新 Changes。编辑器读取无效 UTF-8 或遇到权限错误时保留原文件并禁用保存。

Linux 两端验证初次 Enter 保持窗口，取消后不创建文件。实际保存没有尾部换行的两行文本后，磁盘字节一致，最后一行补入换行。再次打开读取相同内容。notes.txt 保留在磁盘上并从 Changes 消失，HEAD、index、Beacon 和预览 catalog 不变。[回放结果](linux-gitignore-editor/result.json) · [原版编辑器](linux-gitignore-editor/tauri-editor-open.png) · [预览编辑器](linux-gitignore-editor/gpui-editor-open.png)

AT-SPI 验证 Close、文本框、Cancel 和 Save 的 Tab 顺序及 Esc 返回入口。拖动右下角 78px 时，两端文本框高度均增加 78px。切库后旧窗口消失，取消后迟到的读取结果不影响状态栏。已发起的写入可在关闭编辑器后完成，后开的操作历史窗口保持打开。在 1200 × 800 窗口中，以 x914 处灰度大于 218 测量，编辑器原版浅色内区为 y165–635，原生版为 y164–635。macOS 和 Windows 的编辑器场景、字体及背景模糊待比对。

`capture-startup.py --workspace-menu --gitignore-editor` 回放编辑器的取消、保存状态提示及保存后重新读取，比较规则原始字节、index、HEAD、未改动的工作树文件与预览 catalog。Linux 两端用独立仓库通过，托管工作流增加 macOS、Windows 的同项验证。

ef5822c 的首次托管回放记录了三项识别差异。Windows 原版弹窗已经打开，整窗 OCR 漏掉了 Cancel。Windows 原生的第一次粘贴尚未消费剪贴板，回放已经替换第二行文本。macOS 两端均产生了 `.gitignore`，宽状态栏截图漏读短暂的保存提示。脚本现在按标题定位 Cancel，在第一行可见后发送第二次粘贴，并单独读取底栏文字。修订版已通过 Linux 双端。[首次托管记录](https://github.com/Yangshifu1024/GitWave/actions/runs/46293516279)

8f33cc8 的 macOS 15 arm64 和 Windows Server 2025 编辑器回放均通过。取消未写入文件，保存后两端都读到 `# fixture ignore\n*.txt\n`，保存提示可见，重新打开读到相同内容。两端的 HEAD、index 和工作树摘要逐项一致，预览 catalog 保持原值。各平台截图保留用于字体、底栏和弹窗样式的后续验收。[macOS 结果](macos-gitignore-editor/result.json) · [Windows 结果](windows-gitignore-editor/result.json) · [托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46294313237)

## 第三十九步 · 合并冲突原版基准

`node fixture.mjs <新目录> --merge-conflict` 生成 Atlas 的可重复合并冲突，固定 HEAD 为 c91032b。该夹具让 conflict-demo.txt 在 index 保有 base、ours、theirs 三个阶段。原有 315 提交夹具也已重新生成核对。

Linux 原版在顶部显示合并状态。点 Resolve 后进入独立的冲突工作区。选中文件载入三个版本和带标记的工作树内容。Use ours 和 Use theirs 只更新编辑器，未改变三个 index 阶段。Esc 在草稿有改动时弹出确认，取消可返回编辑。Mark resolved 后只保留暂存的 incoming 行，HEAD 与 MERGE_HEAD 保留。Abort merge 恢复 local 行并关闭合并状态。[Git 记录](linux-conflict-baseline/result.json) · [顶部提示](linux-conflict-baseline/tauri-merge-banner.png) · [冲突工作区](linux-conflict-baseline/tauri-conflict-file-loaded.png) · [草稿确认](linux-conflict-baseline/tauri-dirty-close.png) · [已处理状态](linux-conflict-baseline/tauri-resolved-banner.png)

### 原生文本冲突工作区

Linux 以两套独立的 Atlas 和 Beacon 回放打开冲突、选用双方内容、取消草稿关闭、标记已解决和中止合并。两端三个阶段的初始 index、解决后的 index 以及中止后的 index 逐项相同，HEAD、Beacon 和预览 catalog 保留原值。[双端回放](linux-merge-conflict/result.json) · [原生顶部提示](linux-merge-conflict/gpui-merge-banner.png) · [原生冲突工作区](linux-merge-conflict/gpui-conflict-file-loaded.png) · [原生草稿确认](linux-merge-conflict/gpui-dirty-close.png)

原生 Mark resolved 在取得 Git index 写锁后再验证阶段对象、模式和工作文件。额外回放检查既有 index.lock 和对象库写入失败，冲突文件与 index 字节保持原值。外部结束合并会关闭失效的草稿提示。原生 Abort merge 使用系统 Git 的 merge --abort，另行验证了无关 README 编辑在中止后保留。文本编辑入口拒绝非 UTF-8 与非普通文本冲突。

Linux 1200 × 800 的冲突工作区已对照。三方预览高度、编辑区域首行、按钮图标和冲突行着色仍有差异。原版 Preview prompt 和 Explain 的交互、macOS 与 Windows 的冲突场景以及合并提交的三端回放待验收。[原版冲突文件](linux-merge-conflict/tauri-conflict-file-loaded.png) · [原生冲突文件](linux-merge-conflict/gpui-conflict-file-loaded.png)

`capture-startup.py --workspace-menu --merge-conflict` 在独立夹具中重放上述标准流程，核对未保存草稿时的文件字节与三个 index 阶段、暂存后的文件与合并状态，以及中止后的 index、HEAD、Beacon 和预览 catalog。Linux 两端已跑通，macOS 与 Windows 加入同一托管回放矩阵。

ac02106 的 macOS 15 arm64 和 Windows Server 2025 冲突回放均通过。原版与 GPUI 的初始 index、标记已解决后的 index、中止后的 index 和 HEAD 在各平台逐项相同。工作区目录中的 notes.txt 和 Beacon 内容保留，预览 catalog 摘要一致。f0632e6 在三个平台的原生构建、Clippy 和 22 项测试也已通过。[macOS 回放](macos-merge-conflict/result.json) · [Windows 回放](windows-merge-conflict/result.json) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46296419859) · [原生检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46296018087)

## 第四十步 · 冲突标记、三方预览与区块导航

原生编辑器用 GPUI Kit 的文本装饰显示冲突标记和区块正文。输入变更在后台解析当前文本，待最新结果可用后更新计数和导航。区块按钮选择对应字节范围并滚动到标记起点。Linux 两端实际回放切到屏外的第二区块、回到首区块、再删除第二区块。界面计数从 2 降至 1，工作树字节、index 和预览 catalog 均保持原值。另行验证了原生 UTF-8、diff3 与 CRLF 选区。[回放结果](linux-conflict-markup/result.json) · [原版导航](linux-conflict-markup/tauri-next-hunk.png) · [原生导航](linux-conflict-markup/gpui-next-hunk.png)

在 Linux 1200 × 800 的两端截图中，x600 处三方预览底线均为 y298，编辑区均起于 y299。首行冲突标记从 x268 开始，前景与背景色值相同。WebKit 的底色高 16px，GPUI Kit 填满 20px 行高，字形度量也仍有差异。原版 Preview prompt 和 Explain 以及新样式在 macOS 与 Windows 的截图比对待完成。[原版初始状态](linux-conflict-markup/tauri-initial.png) · [原生初始状态](linux-conflict-markup/gpui-initial.png)

37a9ca7 的三平台原生构建、Clippy 和 23 项测试均通过，macOS 与 Windows 的冲突标准功能回放也已通过。托管步骤仍使用单区块夹具。[原生检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46297282434) · [托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46297282437)

## 第四十一步 · AI 冲突请求绑定仓库

Linux 原版 Preview prompt 已归档，显示本地准备说明、脱敏计数，以及将发送的 system 和 user 两条消息。此基准只打开弹窗，未向服务商发送。[原版截图](linux-conflict-ai-baseline/tauri-prompt.png)

共享核心允许冲突任务显式指定 Workspace 内的仓库。预览与后续发送使用同一份脱敏文本，直接 Explain 也读取同一仓库。以本机模拟服务验证了同名文件的两个仓库、预览和直接发送的请求体、仓库级离线设置，以及旧预览跨库发送失败。若原仓库 ID 被重新关联到另一目录，旧预览会失效。显式仓库内已无该冲突时直接解释会失败。这两种情况的模拟服务均收到零次请求。GPUI 弹窗与解释侧栏仍待接入。

## 第四十二步 · 原生冲突 Preview prompt 与 Explain

GPUI 冲突工作区增加 Preview prompt 和 Explain。打开预览只在本地准备并展示两条脱敏消息。原版和 GPUI 在 Linux 使用独立夹具和同一个本机模拟服务。打开预览、首次按 Enter 与取消均为零次请求。重新打开后，第三次 Tab 聚焦 Send and generate，Enter 发送一次。直接 Explain 也只发送一次，四次请求体完全相同，合成邮件在请求中替换为 `[EMAIL]`。HEAD、index、冲突工作文件和预览 catalog 保持原值。[双端结果](linux-conflict-ai/result.json) · [原版预览](linux-conflict-ai/tauri-prompt.png) · [原生预览](linux-conflict-ai/gpui-prompt.png)

Linux AT-SPI 核对预览的 Close、Cancel 和 Send and generate 焦点顺序。点正文后按 Esc 能撤销预览并返回触发按钮。模拟服务迟到时切换仓库会终止客户端等待，旧回复不会显示。等待期间 Abort merge 不会操作 Git。外部结束合并后，原生侧关闭已失效的预览，服务端没有新增请求。[外部结束前](linux-conflict-ai/gpui-before-external-abort.png) · [外部结束后](linux-conflict-ai/gpui-external-abort.png)

Linux 1200 × 800 窗口中的 Explain 侧栏两端均从 x880 开始，宽 320px。以浅色内区测量，预览两端在 y134 的横向区间均为 x201–998，x993 的纵向区间为原版 y104–695、GPUI y106–694。原版背景模糊、部分字形及文本内距仍有差异。原生当前使用原版默认的英语答复，Tauri 已保存的答复语言待迁移。macOS 和 Windows 的 AI 界面回放待验收。[原版解释](linux-conflict-ai/tauri-direct.png) · [原生解释](linux-conflict-ai/gpui-direct.png)

## 第四十三步 · AI 冲突桌面回放

`capture-startup.py --workspace-menu --conflict-ai` 为每端准备独立的冲突仓库，把离线 provider 指向同一回环模拟服务。回放核对打开、首次 Enter 和取消未产生请求，随后分别验证键盘发送与直接 Explain 的两条回复确已显示。两次响应有不同文案，提交给服务的脱敏消息保持一致。结束时比对 HEAD、MERGE_HEAD、index、工作文件和预览 catalog。Linux 双端通过，macOS 与 Windows 已加入托管矩阵。

325a03b 已通过 Linux、macOS 和 Windows 原生构建、Clippy 和 23 项测试。[三端检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46298667566) · [AI 托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46299033687)

## 第四十四步 · 从 Changes 完成 merge commit

Linux 两端从冲突工作区执行 Use theirs 和 Mark resolved，关闭工作区后在 Changes 输入提交消息，按 Ctrl+Shift+Enter 完成合并，再用 View commit in History 打开新提交。两端的两个 parent 顺序、提交消息、tree 及 index 逐项相同。MERGE_HEAD 已清除，Beacon、未跟踪 notes.txt 和预览 catalog 均保持原值。macOS 和 Windows 的同路径回放待接入。[Git 结果](linux-finish-merge/result.json) · [原版 History](linux-finish-merge/tauri-new-merge-in-history.png) · [原生 History](linux-finish-merge/gpui-new-merge-in-history.png)

另在两份独立夹具选择 Use ours 并标记已解决。此时 index 与 HEAD 相同，Changes 中提交按钮禁用。输入消息并按相同快捷键后，两端仍显示 All conflicts resolved，HEAD 和 MERGE_HEAD 保持原值。[零暂存差异回放](linux-finish-merge/without-staged-changes.json)

## 第四十五步 · 合并提交托管回放

`capture-startup.py --workspace-menu --finish-merge` 复用隔离冲突夹具，从 Changes 提交后等待横幅收起和 View commit in History 坐标稳定，再核对 History 列表与选中详情中的提交标题。Git 校验增加了 incoming 的完整 tree、两个 parent 的顺序，以及 `notes.txt` 仍为唯一未跟踪文件。Linux 新入口和原有 Abort merge 回放均通过，macOS 和 Windows 已加入托管矩阵。

## 第四十六步 · Windows AI 回放与 macOS 打开预览诊断

be40ac1 的 Windows Server 2025 托管回放通过。原版和原生版首次 Enter 与取消均无请求，打开预览后使用键盘确认和直接 Explain 的脱敏消息一致，Git 状态和预览 catalog 摘要保留。[Windows 结果](windows-conflict-ai/result.json) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46299033687)

同轮 macOS 的两端回放点击 Preview prompt 后都停在冲突工作区。脚本现在保存首次动作后的焦点与截图。只有仍未显示遮罩才重试一次鼠标，仍停留在工作区时才用 AXPress 激活同名按钮。结果保存两端各自的入口方式，若原版与 GPUI 使用不同入口则判失败。Linux 修订版两端的两次打开均由首次鼠标完成，发送计数、请求体和 Git 校验均通过。macOS 鼠标入口仍在复测。[macOS 首轮结果](macos-conflict-ai/first-run-result.json) · [原版首轮截图](macos-conflict-ai/first-run-tauri-prompt-failure.png) · [原生首轮截图](macos-conflict-ai/first-run-gpui-prompt-failure.png)

## 第四十七步 · Fetch 原版基准与仓库绑定

Linux 原版从标题栏 Fetch 获取了本地临时远程的一个新提交。操作中底栏显示 Fetching…，完成后 History 显示新 `origin/main`，Pull 的计数和分支落后计数均为 1，Operation history 记录 Atlas Fetch 成功。Atlas 的本地 HEAD、index、未暂存文件及 Beacon 保留原值。[运行记录](linux-fetch-baseline/result.json) · [进行中](linux-fetch-baseline/tauri-after-fetch.png) · [完成后](linux-fetch-baseline/tauri-updated-history.png) · [操作历史](linux-fetch-baseline/tauri-operation-history.png)

共享 Fetch 用例支持显式选择 Workspace 内的 repo ID。测试将 Beacon 保持为 catalog 的活动仓库，显式 Fetch Atlas；只更新 Atlas 的远程跟踪引用，两份本地 HEAD 与 Beacon 的远程跟踪引用保持原值。无效 ID 返回仓库不存在错误，原版 Tauri 调用沿用活动仓库。GPUI 标题栏操作和进度状态待接入。

## 第四十八步 · 归档合并提交三端对照

863fd2c 的 macOS 15 arm64 和 Windows Server 2025 合并提交回放通过。每个平台的原版和 GPUI 均在 View commit in History 后选中新提交，提交详情显示对应标题。三平台的两个 parent 依序为 `c91032b2`、`792f6569`，合并 tree 同为 `9ccca67e`，与 incoming tree 一致。`notes.txt` 保持未跟踪，Beacon 和预览 catalog 摘要保持原值。[macOS 回放](macos-finish-merge/result.json) · [Windows 回放](windows-finish-merge/result.json) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46299790834)

## 第四十九步 · GPUI 标题栏 Fetch 与 Linux 回放

标题栏 Fetch 在操作开始时固定 Workspace 与 repo，后台调用共享用例。状态栏显示 Fetching…、进度和取消，切换仓库时仍能取消原来的操作。操作历史按发起仓库记录结果，History、工作区状态与 Repo health 在后台返回后刷新。失败时如果已有弹窗，GPUI 等它关闭后再显示错误详情；这一行为已用延迟返回 HTTP 500 的回环端点验证。[操作历史仍可操作](linux-fetch/gpui-queued-error-failed-while-history-open.png) · [随后显示的错误](linux-fetch/gpui-queued-error-queued-fetch-error.png)

Linux 1200 × 800 下，取同一夹具的两份副本，用暂停的 Git Smart HTTP 回环请求验证成功、取消及切换到 Beacon 后取消。两端成功时只推进 Atlas 的 `origin/main`，History 显示新提交，分支落后计数为 1；取消时跟踪引用保留旧值。两端的 HEAD、index、工作树与 Beacon 均未变化。原版与 GPUI 的无效远程错误文本相同，首次 Enter 保持弹窗，Esc 关闭，操作历史标记失败。[回放结果](linux-fetch/result.json) · [原版进行中](linux-fetch/tauri-success-fetching.png) · [GPUI 进行中](linux-fetch/gpui-success-fetching.png)

本步仍有可见差异。GPUI 进度下划线在进行中截图可见，原版相应帧未绘出；字体栅格和结束淡出尚待对照，Pull 和 Push 的按钮区域仍为空。认证挑战与重试、其他 Fetch 入口、实际超时回放及 macOS 和 Windows 桌面回放仍待补齐。[原版标题栏](linux-fetch/tauri-success-before-fetch.png) · [GPUI 标题栏](linux-fetch/gpui-success-before-fetch.png)

## 第五十步 · macOS AI 预览发送焦点诊断

6ae7dee 的 macOS 15.8.2 arm64 复测中，Tauri 与 GPUI 都在鼠标重试后经 AXPress 打开及重新打开 Preview prompt；前三次 Tab 加 Enter 后，两个界面都停留在已打开的预览。原提交的 Windows 复测通过。macOS 的鼠标入口和键盘发送未通过。[诊断结果](macos-conflict-ai/second-run-result.json) · [原版键盘发送后](macos-conflict-ai/second-run-tauri-sent-failure.png) · [GPUI 键盘发送后](macos-conflict-ai/second-run-gpui-sent-failure.png) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46300024139)

回放现在采集 macOS 打开预览后、每次 Tab 后及失败时 Enter 后的辅助功能焦点。键盘未发送且预览仍打开时，再尝试鼠标和 AXPress，以便继续检查发送后的响应及脱敏请求。验收要求首次鼠标点击打开预览，并以键盘发送。每端的模拟响应序号独立，Linux 和 Windows 仍执行原有三次 Tab 和 Enter。

## 第五十一步 · Fetch 凭证提示原版基准

在 Linux 原版的隔离仓库中，回环 Git HTTP 服务对 `origin` 返回 401，随后弹出 Authentication required。用户名获得初始焦点，空字段按 Enter 不发起重试，令牌字段遮罩显示，保存到系统 keychain 默认选中。按 Esc 关闭后，操作历史记录 Atlas Fetch Cancelled，服务没有收到凭证。[原版提示](linux-fetch-auth-baseline/tauri-auth-prompt.png) · [取消记录](linux-fetch-auth-baseline/tauri-auth-cancel-history.png)

在同一仓库配置公共 `aaa-public` 镜像和需要凭证的 `origin`。取消勾选保存后提交有效测试凭证，重试只访问 `origin`，History 显示新的 `origin/main`，操作历史记录成功。单远程回放也验证了带凭证的 `git-upload-pack` 传输。使用无效测试凭证后显示错误，没有再次打开凭证框。HEAD、index、工作树与 Beacon 保留原值。服务记录路径和凭证匹配结果，测试凭证仅用于回环端点。GPUI 凭证框与按远程重试仍待迁移。[回放结果](linux-fetch-auth-baseline/result.json) · [已填写凭证](linux-fetch-auth-baseline/tauri-auth-populated.png) · [失败弹窗](linux-fetch-auth-baseline/tauri-auth-wrong-error.png)

## 第五十二步 · GPUI Fetch 凭证提示与重试

GPUI 收到 Fetch 认证挑战后按发起仓库保留该操作。提示等待现有弹窗退出；恢复期间 Fetch 按钮禁用。用户名获得初始焦点，访问令牌遮罩显示，保存凭证默认选中。Linux 的 Tauri 与 GPUI 均验证了空字段 Enter、Tab 到保存复选框、Space 取消勾选，以及用 Tab 和 Enter 提交。取消只记录一次 Cancelled，错误令牌只显示一次错误。正确凭证重试后刷新 History，隔离的 Git 凭证助手收到勾选保存的测试凭证。[回放结果](linux-fetch-auth/result.json) · [原版填写状态](linux-fetch-auth/tauri-keyboard-populated.png) · [GPUI 填写状态](linux-fetch-auth/gpui-keyboard-populated.png)

重试固定到发起挑战的远程名称及 HTTP 来源。单远程测试完成了带凭证的 `git-upload-pack`，双远程测试的公共镜像只在首次 Fetch 访问。凭证框打开时改写 `origin` 到另一个回环端口，提交后显示远程认证服务器已变化，服务没有收到重试请求。HEAD、index、工作树和 Beacon 保留原值。[地址变更错误](linux-fetch-auth/gpui-changed-changed-error.png)

在 Linux 1200 × 800 窗口，提示框均宽 480px，x374 的浅色内区为原版 y253–546、GPUI y254–545。背景模糊与字体栅格仍有差异，macOS 和 Windows 的凭证桌面回放待补齐。真实系统 keychain 的回退提示已接入，当前证据覆盖隔离 Git 凭证助手保存。[原版提示](linux-fetch-auth-baseline/tauri-auth-prompt.png) · [GPUI 提示](linux-fetch-auth/gpui-cancel-prompt.png)

## 第五十三步 · Fetch 凭证桌面回放

`capture-startup.py --workspace-menu --fetch-auth` 对两端分别使用隔离目录与同一组回环场景。它验证空字段 Enter、Esc 取消、重新打开、以键盘取消保存并提交、带仿真凭证传输，以及 History 刷新。操作历史须恰好有一次取消和一次成功；Git 检查包含远程跟踪引用、HEAD、index、工作树与 Beacon。回放屏蔽继承的 Git 凭证助手和代理设置，网络记录只含路径和认证结果。Linux 双端通过，macOS 与 Windows 已纳入同一托管矩阵。[回放入口](fetch_auth_replay.py)

## 第五十四步 · macOS AI 第三次回放证据

152eae8 的 macOS 15.8.2 arm64 回放中，两端仍需要 AXPress 打开预览。焦点记录显示首个 Tab 前、三次 Tab 后和 Enter 后，Send and generate 的 AXFocused 都为 false。应用级焦点分别报告原版的 Preview prompt 组及 GPUI 的窗口节点。[焦点记录](macos-conflict-ai/third-run-result.json) · [原版发送焦点](macos-conflict-ai/third-run-tauri-send-keyboard-focus.png) · [GPUI 发送焦点](macos-conflict-ai/third-run-gpui-send-keyboard-focus.png)

鼠标补发后，原版显示了预览回复，但随后直接点击 Explain 未达到第二次请求。GPUI 的回放最终仍停留在预览，回复未显示。Windows 同轮通过。macOS 的鼠标入口、键盘发送和两条解释路径仍待修复与验收。[原版预览回复](macos-conflict-ai/third-run-tauri-sent.png) · [原版直接解释失败](macos-conflict-ai/third-run-tauri-direct-request-failure.png) · [GPUI 发送失败](macos-conflict-ai/third-run-gpui-sent-failure.png) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46301863429)

## 第五十五步 · Pull 原版确认与快进基准

Linux 原版在干净的 Atlas 仓库从标题栏打开 Pull。确认框默认显示 Remote `origin`、Branch `origin/main`、Into `main`，Rebase 和 Stash 均未选中。初始 Enter 保留确认框，随后 Esc 退出时 HEAD 与远程跟踪引用保留原值。[确认框](linux-pull-baseline/tauri-pull-dialog.png) · [首次 Enter](linux-pull-baseline/tauri-initial-enter.png)

重新打开并点击 Pull 后，Atlas 的当前分支和 `origin/main` 快进至临时远程的新提交。History 显示新提交，新增文件内容一致，工作树干净，Beacon 引用保持原值。Operation history 记录 Atlas Pull Succeeded。GPUI 的 Pull 确认框、其他分支选项和实际执行待迁移。[回放结果](linux-pull-baseline/result.json) · [快进后 History](linux-pull-baseline/tauri-updated-history.png)

## 第五十六步 · Pull 仓库绑定

共享 Pull 用例可以接收显式的 Workspace 仓库 ID，并在当前同步锁内解析该仓库。Tauri 保留现有活动仓库入口。双仓库回归测试把 Beacon 设为 catalog 的活动仓库，再显式拉取 Atlas。Atlas 的 HEAD、`origin/main` 和工作树随远程快进；Beacon 及 catalog 的活动仓库保持原值。未知 ID 在访问远程前返回仓库不存在错误。

## 第五十七步 · Fetch 凭证托管回放与 Windows 输入修订

242b25f 的 macOS 15 arm64 回放通过。两端均通过键盘取消，再按键盘流程提交仿真凭证并更新同一 Atlas 跟踪引用。操作历史各有且仅有一条取消和一条成功记录，工作树、index、Beacon 与 GPUI 所用 catalog 均保持原值。[macOS 结果](macos-fetch-auth/first-run-result.json) · [原版操作历史](macos-fetch-auth/first-run-tauri-succeeded-history.png) · [GPUI 操作历史](macos-fetch-auth/first-run-gpui-succeeded-history.png)

同轮 Windows 原版已打开 Atlas，OCR 将 `bilingual` 误读，阻断后续输入。GPUI 已显示凭证框，失败图里用户名和令牌都接收了第二份仿真输入。脚本现在用稳定的标题词识别 Atlas，并等待第一份输入实际出现在用户名框后，再替换剪贴板并粘贴令牌。修订后的 Linux 两端回放通过，Windows 待重跑。[Windows 首轮结果](windows-fetch-auth/first-run-result.json) · [原版界面](windows-fetch-auth/first-run-tauri-atlas-failure.png) · [仿真输入失败](windows-fetch-auth/first-run-gpui-before-submit-failure.png) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46303603800)

## 第五十八步 · GPUI Pull 确认、执行与恢复

标题栏 Pull 读取所选仓库的落后计数。确认框按上游预选远程和分支，提供可切换的远程、分支及 Rebase、Stash 选项。执行、取消、超时与凭证重试复用同步状态栏，操作历史记录发起仓库。Linux 默认路径对照通过，首次 Enter 保持弹窗，Esc 退出保留引用，确认后快进并刷新 History。[原版确认](linux-pull-baseline/tauri-pull-dialog.png) · [GPUI 确认](linux-pull/gpui-default-pull-dialog.png) · [回放结果](linux-pull/result.json)

原版和 GPUI 都完成了切换至 `backup/feature/incoming`，勾选 Rebase 和 Stash 后变基本地提交，并恢复未跟踪文件。两端的 `origin/main` 和 Beacon 引用保持原值。GPUI 另通过携带仿真凭证的完整快进回放，操作历史只有一次 Atlas Pull Succeeded。[原版选项](linux-pull/tauri-options-options-chosen.png) · [GPUI 选项](linux-pull/gpui-options-options-chosen.png) · [认证重试结果](linux-pull/gpui-auth-auth-retry-history.png)

GPUI 执行和凭证重试前核对确认的目标分支，并在网络结束后、写入前再次核对。外部切换分支的桌面回放中，两条本地分支和远程跟踪引用保持原值。新增 Git 回归覆盖传输中切换分支或新增 stash，自动恢复在目标或 stash 列表变化时停止，已存在的 stash 条目保持原顺序。[目标变更错误](linux-pull/gpui-destination-destination-error.png)

Linux 1200 × 800 下，原版及 GPUI 确认框均宽 480px，x370 的内区为原版 y218–581、GPUI y219–581。背景模糊、字体栅格和下拉框细节仍有差异。macOS 和 Windows 的 Pull 桌面回放待接入。

## 第五十九步 · Fetch 凭证三端通过证据

cf20d49 的 Windows Server 2025 与 macOS 15 arm64 双端回放通过。原版与 GPUI 的操作历史均恰好有一次 Atlas Fetch Cancelled 和一次 Atlas Fetch Succeeded，服务端完成带仿真凭证的 `git-upload-pack`。HEAD、index、工作树、Beacon 和 GPUI catalog 均保持原值。Linux、macOS 与 Windows 的同一 Fetch 凭证路径已有通过记录，三端外观验收仍按逐项对照执行。[Windows 结果](windows-fetch-auth/second-run-result.json) · [macOS 结果](macos-fetch-auth/second-run-result.json) · [Windows 原版历史](windows-fetch-auth/second-run-tauri-succeeded-history.png) · [Windows GPUI 历史](windows-fetch-auth/second-run-gpui-succeeded-history.png) · [托管执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46304829274)

## 第六十步 · Pull 托管回放入口

`capture-startup.py --workspace-menu --pull` 在独立仓库对照两个场景。先验证初始 Enter、Esc 确实关闭确认框、点击确认后的快进，再选择 `backup/feature/incoming` 同时启用 Rebase 与 Stash。回放核对提交父链、上游修改、本地对同一文件的另一段修改、未跟踪内容，以及 Beacon 的 HEAD、refs、index 和工作树。Linux 双端通过，macOS 和 Windows 已纳入托管矩阵。[回放入口](pull_replay.py) · [Linux 结果](linux-pull/portable-result.json)

cae8893 的原生构建三端通过。该提交的 Windows Fetch 与 AI 桌面作业在启动应用前分别遇到 Chocolatey 的 Tesseract 下载 503 和超时，流程现会重试安装。[构建执行](https://github.com/Yangshifu1024/GitWave/actions/runs/46305688857) · [Windows 下载日志](https://github.com/Yangshifu1024/GitWave/actions/runs/46305688859/job/141480372930)

## 第六十一步 · Push 原版确认、标签和强制推送基准

Linux 原版确认框默认显示 Remote `origin`、Branch `main`、To `origin/main`，提交上的标签和 Force push 均为未选中。首次 Enter 保留确认框，Esc 退出时远程引用保持原值。默认确认只推进远程 `main`；再次打开并勾选标签后，远程才收到指向该提交的 `v-fixture-tip`。[原版确认框](linux-push-baseline/tauri-push-dialog.png) · [勾选标签](linux-push-baseline/tauri-tag-enabled.png)

另用一份临时远程制造分歧。默认确认显示 non-fast-forward 错误，远程保留其提交。重新打开并明确勾选 Force push 后，远程更新到 Atlas 的提交，操作历史各有一次失败和一次成功。两类场景中 Atlas 的工作树与 Beacon 引用保持原值。[回放结果](linux-push-baseline/result.json) · [分歧错误](linux-push-baseline/tauri-diverged-rejection.png) · [强制推送选项](linux-push-baseline/tauri-force-enabled.png)

## 第六十二步 · Push 仓库绑定

共享 Push 在 Workspace 同步锁内解析显式仓库，Tauri 继续使用活动仓库入口，并保持现有确认参数和返回值。测试让 Atlas 与作为活动仓库的 Beacon 各有不同提交，显式 Push Atlas 时远程 `main` 只移动到 Atlas 的提交。未知仓库不会改变远程引用。

测试还在 Atlas 检出 `side` 后显式推送其 `main` 并选中标签，远程收到指向 `main` 提交的 annotated tag，原标签对象及指向均相同。远程 `side`、旧标签和 Beacon 引用保持原值。

## 第六十三步 · GPUI Push 确认、执行与恢复

标题栏 Push 在已选仓库展示 Remote、Branch、To、提交标签和 Force push。标签及 Force 默认关闭。Linux 回放验证初始 Enter 不提交、Esc 确实关闭确认框、默认只推送分支、选中才推送该提交上的标签，以及分歧分支只有明确选中 Force 才能被覆盖。工作树和其他仓库保持原值。[GPUI 确认框](linux-push/gpui-push-dialog.png) · [Tauri 确认框](linux-push-baseline/tauri-push-dialog.png) · [Force 选项](linux-push/gpui-force-enabled.png)

确认的分支提交和标签对象固定到对象 ID，凭据重试沿用同一批对象。回归在弹窗打开后从外部提交、重绑标签并新增同一提交的标签，确认过的对象仍准确发布，未列出的远程标签保持原值。配置独立 HTTP `pushurl` 时，认证请求发往该地址，验证了首次 401、用户填入凭据、重试并实际更新远程；操作记录只有一次成功。[回放结果](linux-push/result.json) · [认证对话框](linux-push/gpui-auth-prompt.png)

协商前点击取消会在上传前中止，回放没有收到 receive-pack POST。服务器拒绝分支时，错误框和记录显示被拒的引用及原因。分支成功而标签分歧时，页脚列出跳过的标签，操作记录为部分完成。若服务端 hook 仅拒绝标签，分支可能已经发布，当前错误框会显示被拒的标签和 hook 原因。Fetch 凭据和 Pull 回放在同一 GPUI 构建上通过。[取消记录](linux-push/gpui-cancelled-log.png) · [远端拒绝](linux-push/gpui-rejection-result.png) · [部分完成](linux-push/gpui-partial-log.png)

本步桌面证据来自 Linux。GPUI 对话框的遮罩和文本样式仍需逐平台与 Tauri 对照，Windows 和 macOS 的 Push 桌面回放待接入。

## 第六十四步 · Pull 三平台回放结果

从 `de386c5` 的 Windows 与 macOS 回放产物核对两端结果。对照应用均为 v0.12.2 与该 GPUI 候选，两个平台分别通过确认后快进、选择备用远程和分支、带本地修改的 Rebase 和 Stash 恢复，操作记录各有两次成功。Beacon 和预览数据库保持原值。Linux 双端结果已在第六十步归档。截图留在对应作业产物中，留档 JSON 包含系统、应用版本、作业和产物编号。[托管结果](linux-pull/hosted-result.json) · [Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46306711500/job/141483623840) · [macOS 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46306711500/job/141483623848)

## 第六十五步 · Push 托管回放入口

`capture-startup.py --workspace-menu --push` 对照 v0.12.2 与 GPUI。回放从标题栏打开确认框，核对默认未选中的标签和 Force、初始 Enter、Esc 和实际远端引用。正常分支推送不带标签，勾选后才发布标签；分歧分支拒绝普通推送，显式启用 Force 后才移动。裸远端只有预期的分支和标签，两端各记录三次成功和一次失败，Atlas 的本地分支、标签、工作树和 Beacon 均保持原值。Linux 双端通过，Windows 和 macOS 已加入矩阵。[回放入口](push_replay.py) · [Linux 结果](linux-push/portable-result.json)

## 第六十六步 · Stash 保存原版基准

在 Linux 的 v0.12.2 中，标题栏 Stash 打开 Save stash，初始焦点在可选说明输入框，“Stage new files”默认选中。修改说明和选项后按 Esc，HEAD、暂存区、工作树与 stash 列表保持原值。再次打开保留输入与选项。保存成功清空说明，保留上次选择。[原版确认框](linux-stash-baseline/tauri-dialog.png) · [取消后重开](linux-stash-baseline/tauri-reopened-unchecked.png)

取消勾选后，在说明输入框按 Enter 保存。原版将 staged README 和未暂存的 checklist 分别写入 stash 对应树，未跟踪的 notes.txt 留在工作树。恢复夹具后勾选并点击 Save Stash，notes.txt 作为第三父提交保存并从工作树清除。两次均显示 Saved stash，两个 stash 保持新增顺序，Atlas HEAD 与 Beacon 保持原值。[回放结果](linux-stash-baseline/result.json) · [保存反馈](linux-stash-baseline/tauri-saved-with-untracked.png)

## 第六十七步 · Stash 保存的仓库绑定

共享 Save stash 在等待 Workspace 同步锁之前固定仓库，避免切库后将其他仓库的改动收入 stash。锁内保存与 Pull 的自动 stash 串行，Tauri 调用在后台等待，IPC 保留原参数、返回值和包含未跟踪文件的默认值。

回归让 Beacon 保持活动状态并持有不同的暂存修改，显式保存 Atlas 时只将 Atlas 的暂存和未跟踪文件收入 stash。未知仓库不写入引用。锁竞争测试验证无活动仓库时立即返回，独立复验在等锁期间切换到 Beacon，放锁后只写入 Atlas。

## 第六十八步 · Push Windows 托管回放结果

`5a197fb` 的 Windows 回放产物确认 v0.12.2 和 GPUI 均通过默认 Enter 与 Esc、分支与标签分别推送、拒绝普通推送到分歧的分支，以及显式 Force。两端各有三次成功、一次失败，Atlas、Beacon 与预览数据的隔离检查均通过。macOS 作业仍在排队。[托管结果](linux-push/hosted-result.json) · [Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46308196573/job/141488308904)

## 第六十九步 · Push macOS 托管回放结果

同一提交 `5a197fb` 的 macOS Tauri 与 GPUI 回放均通过。两个应用的默认确认、标签勾选和显式 Force 均以实际裸远端的引用验证，两端各有三次成功和一次失败。对照也核对了 Atlas 的本地分支、标签和工作树、Beacon 及 GPUI 使用的数据副本。Push 的确认、标签和 Force 场景在 Linux、Windows、macOS 均已回放。HTTP 凭据和上传前取消的 Push 证据仍来自 Linux。[托管结果](linux-push/hosted-result.json) · [macOS 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46308196573/job/141488308821)

## 第七十步 · GPUI Stash 保存与错误反馈

标题栏接通 Save stash，说明框自动聚焦，初始勾选“Stage new files”。Linux 两端通过 Enter 和按钮保存，核对了暂存树、工作树、未跟踪文件及 stash 的父提交与顺序。Esc 后重开保留草稿和选项，成功后清空说明、保留选项。连续按 Enter 只创建一次 stash。[GPUI 保存框](linux-stash/gpui-dialog.png) · [仓库与文件证据](linux-stash/result.json)

当只剩未跟踪文件且取消勾选时，两端都显示无可保存更改的错误，Dismiss 后保留保存框。外部清空工作树再提交会显示同一错误。保存框关闭后才遇到失败，原仓库仍活动时显示错误框；已经切库时通过状态栏反馈。慢写期间重开同一仓库的保存框，完成后关闭并清空说明。切到 Beacon 已写入的新草稿可在 Atlas 保存结束后继续编辑，取消并重开仍保留。[Tauri 错误](linux-stash/tauri-no-tracked-error.png) · [GPUI 错误](linux-stash/gpui-no-tracked-error.png) · [后台错误](linux-stash/gpui-late-error.png)

本步覆盖 Linux 的保存操作。遮罩、字形和嵌套错误框退出后第二次 Esc 的行为仍有差异。GPUI 在同步或本地写入繁忙时可以编辑草稿，保存按钮等写入空闲后启用。Windows 和 macOS 的保存回放，以及 Stash 列表、详情、Apply、Apply & delete 和 Delete 有待接入。

## 第七十一步 · Stash 保存托管回放入口

`capture-startup.py --workspace-menu --stash-save` 在独立夹具对照 Esc、草稿保留、Enter 保存和选中未跟踪文件后点击保存。除了 UI，回放检查两个 stash 的第一父提交和原 HEAD 一致，第二父提交的树与原 index 一致，以及第三父提交只在包含未跟踪文件时出现。Atlas 的引用、暂存区和工作树按步骤检查，Beacon 与预览数据库保持原值。Linux 双端通过，Windows 与 macOS 已纳入托管矩阵。共享状态栏取样后，Linux 的双端 Push 回放也通过。[回放入口](stash_save_replay.py) · [Linux 结果](linux-stash/portable-result.json)

## 第七十二步 · Stash 侧栏、详情和删除取消的原版基准

Linux v0.12.2 的有条目 Stash 区域默认展开。通过 View 打开详情，左侧显示 README.md、docs/checklist.txt 和 notes.txt，右侧默认显示 README.md 的改动。点选 notes.txt 后显示未跟踪的文件及其新增内容。[侧栏](linux-stash-detail-baseline/tauri-stash-list.png) · [详情](linux-stash-detail-baseline/tauri-stash-detail.png) · [未跟踪文件](linux-stash-detail-baseline/tauri-stash-untracked-diff.png)

从详情打开 Delete，确认框列出三个文件。初始 Enter 按下 Cancel，返回 notes.txt 的 diff；stash、Atlas 的 HEAD 和工作树以及 Beacon 的引用保持原值。[删除确认](linux-stash-detail-baseline/tauri-stash-delete-confirmation.png) · [回放结果](linux-stash-detail-baseline/result.json)

## 第七十三步 · Stash 列表和详情的仓库绑定

共享列表和详情可以按 Workspace 中的显式仓库读取。Atlas 和 Beacon 的隔离用例覆盖列表、按 OID 读取详情、包含第三父提交的未跟踪文件、显式排除未跟踪文件及未知仓库错误。Tauri 保留原列表和详情 IPC，并在 Save stash 进入后台队列之前固定活动仓库 ID。13 项 Stash 相关 Core 测试与 `make check` 通过。

## 第七十四步 · Windows 回放安装重试

`f50f16c` 的 Windows Stash Save 作业完成原生构建。Chocolatey 下载 Tesseract 时返回 504，安装命令结束后路径中没有可执行文件，回放在应用启动前停止。工作流现将安装目录提前加入 PATH，并在每次安装后检查可执行文件是否存在。缺失时走现有三次重试，耗尽后保留安装错误。YAML 格式检查通过，实际 Windows 回放待托管作业。[失败日志](https://github.com/Yangshifu1024/GitWave/actions/runs/46310042269/job/141494136773)

## 第七十五步 · Stash 操作固定条目并保护引用

为 GPUI 增加按指定仓库和已选条目执行 Apply、Apply & delete、Delete 的共享入口。执行时持有 Git 的 `refs/stash` 锁，并核对索引、OID 和消息。条目被前插或替换时返回可读错误。Apply 保留条目；Apply & delete 先恢复工作树，成功后才删除同一条目；Delete 只修改 stash 列表。

回归模拟在恢复过程中用另一个 Git 进程执行 `git stash store`。外部写入被真实引用锁拦住，操作只恢复和移除已选条目，释放锁后可以再次写入。复核也在 linked worktree 独立走通此场景。15 项 Stash Core 测试和 `make check` 通过。

## 第七十六步 · Stash 恢复和删除的原版基准

Linux v0.12.2 从详情执行 Apply 后保留详情和 stash 条目，工作树恢复 README.md、docs/checklist.txt 和未跟踪的 notes.txt，两处修改均为未暂存。此时选择 Apply & delete 会提示三处未提交的更改，初始 Enter 取消。工作树恢复干净后再次执行 Apply & delete，文件重新出现，条目和详情消失，状态栏显示 Stash applied and deleted。[Apply 结果](linux-stash-actions-baseline/tauri-applied-under-detail.png) · [有改动时确认](linux-stash-actions-baseline/tauri-dirty-confirmation.png) · [Apply & delete 结果](linux-stash-actions-baseline/tauri-stash-popped.png)

将恢复出的更改保存为另一个 stash 后，从详情点击 Delete 并确认。原版删除该条目并关闭详情，工作树保持干净，HEAD 和 Beacon 引用保持原值。[删除确认](linux-stash-actions-baseline/tauri-delete-confirmation.png) · [回放结果](linux-stash-actions-baseline/result.json)

## 第七十七步 · GPUI Stash 侧栏和只读详情

选中仓库后读取自己的 stash 列表，有条目时默认展开，点击标题可收起、按 Enter 可再次展开。点条目或 View 打开详情，默认显示 README.md 的补丁，选择 notes.txt 后显示第三父提交中的未跟踪文件。Linux 双端回放核对了首个 diff、未跟踪文件和切至 Beacon 后的隔离，stash 引用与工作树保持原值。[侧栏](linux-stash-detail/gpui-stash-list.png) · [详情](linux-stash-detail/gpui-stash-detail.png) · [结果](linux-stash-detail/result.json)

用约 2.2 MiB 的未跟踪文件触发预览上限，两个桌面应用均先显示上限提示。点击 Load a larger preview 后显示同一文件的补丁。通过辅助功能切换仓库会关闭来源仓库的详情；最小化后用 Git CLI 删除最后一条 stash，恢复窗口时列表刷新为静态标题。[扩展前](linux-stash-detail/gpui-bounded-preview.png) · [扩展后](linux-stash-detail/gpui-expanded-preview.png)

本步覆盖 Linux 的只读路径。侧栏上方的 Branches 区域、详情中的操作按钮、原版的完整 diff 工具栏、遮罩和文字样式仍有差异。Windows 和 macOS 的只读详情回放有待接入。

## 第七十八步 · macOS Stash 保存托管回放结果

`f50f16c` 的 macOS v0.12.2 和 GPUI 回放均通过。对照了 Esc、重开时保留说明和选项、Enter 保存，以及包含未跟踪文件的保存路径。产物记录了两次 stash OID，并确认原 HEAD、Beacon 和预览数据库保持原值。[托管结果](linux-stash/hosted-result.json) · [macOS 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46310042269/job/141494136656)

## 第七十九步 · Stash 详情托管回放入口

`capture-startup.py --workspace-menu --stash-detail` 对照侧栏展开、默认 README.md 补丁、未跟踪文件 notes.txt 和 payload.txt 的大预览。切至 Beacon 时同时确认历史和静态 Stash 标题，无 Atlas 条目。回放前后核对两个仓库的 HEAD、引用、完整 stash 列表、index 和工作树，以及 GPUI 使用的预览数据库。Linux 双端通过，Windows、macOS 已加入矩阵。共享 diff 的逻辑或渲染变动会触发该回放。[回放入口](stash_detail_replay.py) · [Linux 结果](linux-stash-detail/portable-result.json)

## 第八十步 · Windows Stash 保存回放定位修正

安装修正后的 Windows 作业成功启动两个应用。GPUI 保存路径通过。Tauri 截图显示已输入 Draft fixture，但 830 px 高的实际客户区令标题取样漏掉字形，脚本在首次草稿判定停止。回放现相对 Stage new files 复选框定位输入栏。以 Windows 和 macOS 的两版实际截图核对了输入文字，空输入只识别到占位。修订后 Linux 双端完整回放通过，Windows 托管复验待完成。[Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46310966147/job/141497015614)

## 第八十一步 · Windows Stash 详情托管回放结果

`d8b805f` 的 Windows v0.12.2 与 GPUI 均通过侧栏展开、默认 diff、未跟踪文件和大预览回放。Atlas 和 Beacon 的引用、stash 列表、暂存区、工作树及 GPUI 使用的预览数据库保持原值。该次作业覆盖只读详情，macOS 作业仍在排队。[托管结果](linux-stash-detail/hosted-result.json) · [Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46312426177/job/141501647760)

## 第八十二步 · Windows Stash 保存托管回放结果

`19cc674` 的 Windows v0.12.2 和 GPUI 双端回放通过。修正后的定位正确识别原版草稿，完整走通 Esc、恢复说明和选项、保存已跟踪文件及包含未跟踪文件。两次 stash 对象、原 HEAD、Beacon 和预览数据库均通过检查。Stash 保存已有 Linux、macOS 和 Windows 对照结果。[托管结果](linux-stash/hosted-result.json) · [Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46312462037/job/141501766337)

## 第八十三步 · GPUI Stash 恢复、确认与删除

侧栏和详情都已接通 Apply、Apply & delete 和 Delete。Linux 双端从详情回放了 Apply 保留原条目和详情，工作树有变更时提示三处未提交更改，初始 Enter 取消。干净工作树执行 Apply & delete 后恢复文件并移除条目，纯删除则显示三文件摘要，初始 Enter 取消，显式确认才移除条目。[回放结果](linux-stash-actions/result.json) · [脏工作树确认](linux-stash-actions/gpui-dirty-confirmation.png) · [删除确认](linux-stash-actions/gpui-delete-confirmation.png)

外部新增 stash 后，原确认不再适用。回放保留确认前后的两个对象，确认错误提示后返回已刷新的侧栏。错误框打开时无法通过辅助功能启动下层操作，切库会关闭来源仓库的错误框和确认框。用三条含重复 OID 的记录验证快速双击只移除所选条目。[失效条目提示](linux-stash-actions/gpui-stale-error.png)

本步验证 Linux 的操作路径。完整 diff 工具栏、遮罩、字形和侧栏上方布局仍有差异。Windows 与 macOS 的操作回放有待接入。

## 第八十四步 · Stash 操作托管回放入口

`capture-startup.py --workspace-menu --stash-actions` 从侧栏 Apply，再走详情中的 Apply & delete 和 Delete。初始 Enter 会取消脏工作树提示和删除确认。显式继续时，回放确认原有的无关文件内容未变、各文件已恢复，并逐步核对所选和未选 stash 的 OID 及顺序。最后只剩未选条目，Atlas 的 HEAD、Beacon 和预览数据库均保持原值。Linux 双端通过，Windows 和 macOS 已纳入托管矩阵。[回放入口](stash_actions_replay.py) · [Linux 结果](linux-stash-actions/portable-result.json)

## 第八十五步 · Branches 侧栏的原版基准

在 Linux 的 v0.12.2、1200 × 800 客户区、96 DPI 和 C.UTF-8 下回放。Atlas 的本地分支是 `main` 和 `feature/localize`，独立裸仓库提供 `origin/main` 与 `origin/team/topic`。后者比 `feature/localize` 多一个提交，用于区别两次定位。Branches 位于 Repo health 和 Stash 之间。LOCAL 默认展开、当前分支显示 HEAD，`feature` 和 ORIGIN 默认折叠。展开 ORIGIN 后显示仍折叠的 `team`，与本地同名的 `origin/main` 省略。[默认侧栏](linux-branches-baseline/tauri-branches-default.png) · [展开远程组](linux-branches-baseline/tauri-remote-group-open.png)

分别单击 `feature/localize` 和 `origin/team/topic`，History 选中各自 tip，详情显示对应提交。单击期间 Atlas 的 HEAD、引用和工作树保持原值。右键本地行会打开含 Checkout、Push to 'origin'、New Branch 和 Copy Branch Name 的菜单。双击本地行切换 HEAD 到 `feature/localize`，其余引用和 Beacon 保持原值，工作树干净。[本地定位](linux-branches-baseline/tauri-local-tip.png) · [右键菜单](linux-branches-baseline/tauri-local-context.png) · [远程定位](linux-branches-baseline/tauri-remote-tip.png) · [双击结果](linux-branches-baseline/tauri-local-checked-out.png) · [回放结果](linux-branches-baseline/result.json)

## 第八十六步 · Windows Stash 操作回放定位修正

Windows 的 GPUI 回放通过 Apply、Apply & delete、Delete 和未选条目保护。原版在 Apply 后停止，截图中的客户区实际为 1200 × 830，固定 OCR 区域截掉 Apply & delete 的文字。现在以蓝色 Apply 按钮为基准，识别其左侧完整的 Apply & delete 文字。实际 Windows 双端截图均能命中，Linux 双端完整回放通过。Windows 托管复跑待完成。[首轮结果](linux-stash-actions/windows-first-run.json) · [Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46313805787/job/141505964852)

## 第八十七步 · Windows Stash 恢复和删除托管回放结果

`1027807` 的 Windows v0.12.2 与 GPUI 完整通过。双端均验证 Apply 保留条目、脏工作树提示的初始 Enter 取消、显式继续后保留工作树原有文件、删除框的初始 Enter 取消，以及确认删除只影响选中的条目。实际 OID、工作树、Beacon 和预览数据库均核对通过。macOS 仍待回放。[托管结果](linux-stash-actions/hosted-result.json) · [Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46314652089/job/141508664009)

## 第八十八步 · GPUI Branches 侧栏与只读定位

Branches 位于 Repo health 和 Stash 之间。按原版显示本地组、远程组和首层前缀文件夹，隐藏与本地分支短名相同的远程条目。切库后恢复分组展开状态，当前仓库的分支选中状态重新初始化。选中行显示短 SHA 和日期，或上游分支。Linux 1200 × 800 双端采样中，Branches、LOCAL、main、HEAD、feature、ORIGIN 和 Stash 的文字中心纵坐标相差至多 1 px。字形宽度和辅助边距仍需继续对照。[GPUI 默认布局](linux-branches/gpui-branches-default.png) · [双端结果](linux-branches/result.json)

在 Changes 单击本地分支回到 History 并选择正确提交，按 Enter 选择远程分支也能定位。两端回放使用同一对本地和远程 tip，逐步检查 HEAD、引用、暂存区、工作树、Beacon 和预览数据库。标题折叠后按 Enter 重开。单独变更当前分支 upstream 且 tip 不变时，GPUI 刷新上游文案。仓库读取失败显示 Error，使用辅助功能切到 Beacon 后旧错误框关闭，Beacon 保留选中和键盘焦点。[本地定位](linux-branches/gpui-local-tip.png) · [远程定位](linux-branches/gpui-remote-tip.png) · [读取错误](linux-branches/gpui-read-error.png)

本步验证 Linux 的只读交互。双击切分支、分支右键操作和 Windows、macOS 回放仍待接入。GPUI Clippy、24 项原生测试和构建通过。

## 第八十九步 · 双击切分支的原版基准

Linux v0.12.2 中，双击被 linked worktree 占用的分支会先显示阻止提示，当前分支和工作树保持原值。双击未被占用的分支时显示三处未提交更改，并提供 Cancel、Discard 和 Stash & switch。初始 Enter 保持确认框打开，Esc 取消。HEAD、暂存区和工作树均核对过。[占用提示](linux-branch-checkout-baseline/tauri-occupied-checkout.png) · [脏工作树确认](linux-branch-checkout-baseline/tauri-dirty-checkout.png) · [按 Enter 后](linux-branch-checkout-baseline/tauri-dirty-after-enter.png)

Stash & switch 切到 `feature/localize` 后，README.md 与目标分支的修改冲突，checklist.txt 和 notes.txt 已恢复。原版显示 “Checked out feature/localize and re-applied stash”，并从 stash 列表移除原条目。回放记录了冲突的三个 index stage，并从 Git 对象验证原 README 内容。后续 GPUI 路径需要把出现冲突视为恢复未完成并保留该条目。[冲突后的原版反馈](linux-branch-checkout-baseline/tauri-stash-switched.png) · [仓库证据](linux-branch-checkout-baseline/result.json)

在同一独立夹具恢复干净后，双击 `origin/team/topic` 创建并切换到 `team/topic`，upstream 为 `origin/team/topic`，当前提交与远程 tip 一致。其余引用和 Beacon 保持原值。[远程双击结果](linux-branch-checkout-baseline/tauri-remote-checkout.png)

## 第九十步 · GPUI 保留恢复冲突中的 Stash

GPUI 的 Apply 和 Apply & delete 在原有 `refs/stash` 引用锁内检查三个条件。有跟踪文件的恢复生成未合并 index 时，报告冲突并保留所选条目。原为未跟踪的文件与目标分支已跟踪路径冲突时，在写入工作树前停止。恢复期间其他 Git 进程改变检出树时，同样保留条目，已恢复到工作树的内容可能还在。[实现](../../../src-tauri/core/src/infrastructure/git/stash.rs)

Linux 桌面回放使用两条 stash。跟踪文件发生冲突后，README.md 保持三方冲突，原 stash 和未选条目顺序均保持原值。未跟踪文件与已跟踪文件同名时显示另一条错误，工作树仍干净，文件内容、两个 stash、仓库引用和预览数据库均保持原值。Core 回归还覆盖文件与目录冲突，以及独立 Git 进程在恢复期间移动 HEAD 的场景。保护适用于 GPUI 的显式 Apply 和 Apply & delete。[跟踪文件冲突](linux-stash-conflicts/gpui-tracked-conflict.png) · [未跟踪路径冲突](linux-stash-conflicts/gpui-untracked-collision.png) · [回放结果](linux-stash-conflicts/result.json)

## 第九十一步 · 原版切分支的无冲突恢复与丢弃

在 Linux v0.12.2 中，从带三处本地更改的 `main` 切到同一 tip 的 `feature/safe-stash`。选择 Stash & switch 后，两个已跟踪文件恢复为未暂存修改，notes.txt 恢复为未跟踪文件。三个文件内容与切换前一致，临时 stash 已移除。[无冲突恢复确认](linux-branch-checkout-baseline/tauri-clean-stash-switch-confirmation.png) · [完成反馈](linux-branch-checkout-baseline/tauri-reapplied-without-conflict.png)

继续双击 `feature/localize`，显式选择 Discard 后切到目标 tip，暂存区的树与目标提交一致，工作树干净，未跟踪的 notes.txt 被移除。其余引用和 Beacon 保持原值。[丢弃确认](linux-branch-checkout-baseline/tauri-discard-confirmation.png) · [切换结果](linux-branch-checkout-baseline/tauri-discarded-and-switched.png) · [仓库证据](linux-branch-checkout-baseline/checkout-choices.json)

## 第九十二步 · 干净工作树切分支的 Core 入口

准备结果固定 Workspace、仓库、当前 HEAD、所选引用和实际目标 tip。执行前在 Workspace 同步锁内重新检查。外部移动目标引用或增加工作树改动时，旧请求停止。远程分支沿用配置远程名的最长前缀，干净切换能创建本地分支并设定 upstream。占用检查读取 Git 的关联工作树登记，覆盖已离线的关联工作树，并跳过裸仓库的默认 HEAD。[Core 入口](../../../src-tauri/core/src/application/branch_checkout.rs)

工作树写入前取得真实 HEAD、分支和 index 锁，用独立 index 完成检出。HEAD reflog 只读、配置锁被持有时在改动文件前停止。目标目录权限导致部分写入失败时，只回退仍与目标版本一致的路径。复审实测恢复了已增加、删除和修改的文件，并保留失败期间外部进程的内容。四项 Core 回归通过。GPUI 侧栏双击和脏工作树的确认与写入将在后续接入。

## 第九十三步 · 冲突保护后的 Windows 常规 Stash 回放

Windows 上以 v0.12.2 对照 `ee77afb`，双端完整通过 Apply、确认与取消、Apply & delete、Delete。两个应用均保留未选条目和工作树中预先存在的无关文件，Beacon 与预览数据库保持原值。该作业验证了冲突保护加入后的常规操作，冲突本身的桌面回放见第九十步的 Linux 记录。[托管结果](linux-stash-conflicts/windows-normal-result.json) · [Windows 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46316185789/job/141513485389)

## 第九十四步 · GPUI 双击切换干净分支

GPUI 侧栏双击先获取当前仓库的切换计划。Linux 双端从 `main` 切到不同 tip 的 `feature/localize`，随后双击 `origin/team/topic` 创建并切到本地 `team/topic`。回放核对了相同 tip、upstream、两条 HEAD reflog、其余引用、Beacon 和预览数据库。写入进行时点击另一分支，提交详情保留本次目标。切到 Beacon 时只更新 Atlas 的 HEAD。[本地切换](linux-branch-checkout/gpui-local-switched.png) · [远程切换](linux-branch-checkout/gpui-remote-switched.png) · [双端结果](linux-branch-checkout/result.json)

分支被关联工作树占用时，两端显示 Cannot switch 和占用原因。Linux 默认窗口下，弹窗与 OK 按钮的上下边界相差至多 1 px。通过辅助功能切库会关闭来源弹窗，目标仓库标签保留焦点。遮罩模糊和字形仍有可见差异。[原版弹窗](linux-branch-checkout/tauri-occupied-checkout.png) · [GPUI 弹窗](linux-branch-checkout/gpui-occupied-checkout.png)

脏工作树的切换暂时在状态栏提示，HEAD 和已有工作树文件保持原值。原版的 Discard 与 Stash & switch 确认、右键入口及 Windows 和 macOS 桌面回放仍待接入。[脏工作树检查](linux-branch-checkout/gpui-dirty-switch-stopped.png)

## 第九十五步 · 脏工作树切换的 Core 写入与恢复

切换计划记录暂存与工作树的状态、路径和内容。确认后在 Git 锁内复核，内容长度相同的外部修改也会使旧计划失效。显式选择 Discard 或 Stash & switch 后，先创建包含暂存、未暂存和未跟踪内容的恢复 stash，并持有 `refs/stash` 锁直至本次写入和结算结束。清理只删除确认过的未跟踪文件。若目标会覆盖忽略文件、嵌套仓库，或 index 含有 `assume-unchanged`、`skip-worktree` 项，切换在写入前停止。[切换用例](../../../src-tauri/core/src/application/branch_checkout.rs) · [文件状态检查](../../../src-tauri/core/src/application/branch_checkout/changes.rs)

四项新增 Core 回归覆盖确认后修改、无冲突恢复、重命名和已暂存后删除的路径、受保护文件、恢复冲突以及原 stash 顺序。独立 Git 夹具同时验证写入时 `git stash drop` 会受锁阻止，权限错误后暂存、工作树和未跟踪内容可从备份读取。工作树由 Git 按路径写入。外部编辑器若恰好在这段写入期间修改即将被替换的文件，该次编辑仍可能被覆盖。[备份引用锁](../../../src-tauri/core/src/infrastructure/git/stash.rs)

## 第九十六步 · GPUI 脏工作树的切换确认

侧栏双击打开带完整分支名的确认框。Linux v0.12.2 和 GPUI 回放分别验证初始 Enter 保持弹窗、Esc 和 Cancel 保留改动、正向和反向 Tab 的焦点顺序，以及实际执行 Stash & switch 和 Discard。恢复后核对三个文件的内容、暂存状态和临时 stash 的移除。丢弃后核对目标 HEAD、index、空工作树、其他引用、Beacon 和预览数据库。GPUI 的辅助功能切库回放确认弹窗关闭，Beacon 标签获得焦点，Atlas 的改动保持原值。GPUI 通过弹窗中的标题组宣读目标分支，原版名称在对话框节点上。[原版弹窗](linux-branch-checkout-dirty/tauri-clean-stash-switch-confirmation.png) · [GPUI 弹窗](linux-branch-checkout-dirty/gpui-clean-stash-switch-confirmation.png) · [双端结果](linux-branch-checkout-dirty/result.json)

默认 1200 × 800 的弹窗上下边界、按钮高度和填充色一致，说明文字换行一致，两个着色按钮横向边界相差至多 1 px。较长的分支名称在两版均显示完整后缀。遮罩模糊和字形仍有差异。GPUI 另验证了拒绝旧确认时保留同长度的新编辑，以及原版会丢弃 stash 的恢复冲突场景改为保留准确的备份内容。Windows、macOS 和其他窗口尺寸的分支切换对照仍待验证。[长分支名](linux-branch-checkout-dirty/gpui-long-title.png) · [旧确认失效](linux-branch-checkout-dirty/gpui-stale-confirmation-stopped.png) · [冲突保留 stash](linux-branch-checkout-dirty/gpui-switch-conflict-stash-kept.png)

## 第九十七步 · 原版分支右键菜单基准

在 Linux v0.12.2 分别右击当前分支、另一条本地分支和远程分支。当前分支的 Checkout 和 Delete 为禁用态，底部没有 Merge、Rebase 或 Interactive rebase。另一条本地分支在 1200 × 800、指定点击位置会裁切最后两项，加高到 1200 × 955 时可看到完整菜单。远程分支菜单标题为完整远程分支名，仅有 Checkout 和 Copy Branch Name。四次回放均通过 Esc 关闭，Atlas 的 HEAD、index、引用和工作树未变化。Beacon 的引用、工作树状态和预览数据库均保持原值。[当前分支](linux-branch-menu-baseline/tauri-current-menu.png) · [默认窗口](linux-branch-menu-baseline/tauri-local-menu.png) · [加高窗口](linux-branch-menu-baseline/tauri-expanded-local-menu.png) · [远程分支](linux-branch-menu-baseline/tauri-remote-menu.png) · [回放结果](linux-branch-menu-baseline/result.json)

单独回放远程菜单。初始 Down 保持菜单焦点，Tab 进入 Checkout，方向键和 Home、End 在两项之间移动。Copy Branch Name 将 `origin/team/topic` 写入系统剪贴板。脏工作树上选择 Checkout 会打开确认框，Esc 保留文件；清理夹具后，从同一菜单切到 `team/topic`，上游为 `origin/team/topic`，HEAD 和 index 均与目标提交一致。[切换确认](linux-branch-menu-baseline/tauri-dirty-remote-menu-confirmation.png) · [切换结果](linux-branch-menu-baseline/tauri-remote-checked-out.png)

## 第九十八步 · GPUI 远程分支菜单

远程分支行支持右键与 Shift+F10。Linux 双端回放核对了初始 Down、Tab 和 Home、End 的焦点顺序，键盘复制后系统剪贴板为 `origin/team/topic`。Esc、复制和点击菜单外侧归焦到触发行。点击 Beacon 标签时第一次关闭菜单，仓库选择保持原值。Checkout 沿用双击的切换确认和写入入口，取消保留工作树文件，干净切换创建本地分支并跟踪同一个上游。回放核对目标提交、index、工作树、Beacon 与预览数据库。[菜单](linux-remote-branch-menu/gpui-remote-menu.png) · [键盘打开](linux-remote-branch-menu/gpui-keyboard-open.png) · [复制反馈](linux-remote-branch-menu/gpui-copied-status.png) · [双端结果](linux-remote-branch-menu/result.json)

在 1200 × 800 的 Linux 窗口中，两端菜单边框的尺寸、颜色与鼠标相对位置一致，分隔线边界一致。文字栅格化、阴影和辅助功能中的菜单根节点仍有差异。文件和远程分支菜单共用弹层绘制与键盘导航。文件右键的忽略、丢弃和取消回放通过。通过辅助功能在两类菜单之间切换时只打开一个菜单，Esc 后归焦到最新触发行；打开其他对话框或切库会关闭菜单。本地分支菜单以及 Windows、macOS 的桌面回放仍待接入。[切换确认](linux-remote-branch-menu/gpui-dirty-remote-menu-confirmation.png) · [切换结果](linux-remote-branch-menu/gpui-remote-checked-out.png)

## 第九十九步 · 原版重命名与上游设置基准

Linux v0.12.2 的 Rename Branch 打开时聚焦输入框，预填完整名称。输入新名称后按 Esc，分支引用和 index 保持原值。尝试重命名为已存在的 `main` 时，错误显示在输入框下方，引用保持原值。从错误状态修改为 `feature/relabeled` 后按 Enter，重命名成功，原提交和上游继续关联到新分支。[默认输入](linux-local-branch-metadata-baseline/tauri-rename-default.png) · [重名错误](linux-local-branch-metadata-baseline/tauri-rename-existing-error.png) · [成功结果](linux-local-branch-metadata-baseline/tauri-renamed-result.png)

Tracking 的选项包括 No upstream、已被侧栏隐藏的 `origin/main` 和 `origin/team/topic`。为 `feature/localize` 设置 `origin/team/topic` 后，Git 查询到相同上游；重命名后打开 Tracking，当前说明和选中值仍为该上游。选择 No upstream 后，原 `.remote` 和 `.merge` 配置项均移除。回放验证 Atlas 的 HEAD、index 和工作树，Beacon 的引用与工作树状态，以及预览数据库。[选项](linux-local-branch-metadata-baseline/tauri-tracking-options.png) · [重命名后回显](linux-local-branch-metadata-baseline/tauri-tracking-prefilled.png) · [回放结果](linux-local-branch-metadata-baseline/result.json)

## 第一百步 · 原生 Tracking 的仓库绑定与配置写入

Core 准备结果固定仓库、分支 tip 和初始配置。可选上游包含侧栏折叠或隐藏的实际远程引用，排除远程 HEAD。确认后通过 Git 的 HEAD、分支引用和配置锁复核。远程引用在确认期间改由其他 remote 或其他源分支提供时，旧确认失效。配置在副本中更新，`.remote` 和 `.merge` 一起发布。[Core 入口](../../../src-tauri/core/src/application/branch_tracking.rs)

测试覆盖切库、源分支移动、远程引用消失、自定义 fetch refspec、同名本地分支、配置锁争用以及设置和清除。对条件 include、worktree 覆盖和多值配置，确认会报告冲突，已有配置保持原值。配置文件为符号链接时，锁定逻辑路径和实际目标。此步交付 Core，原生 Tracking 对话框尚待接入。

## 第一百零一步 · 原生 Rename 的写入与恢复

重命名计划固定仓库、源分支及其提交。普通名称在源引用仍有效时先发布目标。父子名称转换保留恢复引用，再释放旧命名空间。目标仅在持真实引用锁且不存在同名分支时写入。主工作树和已登记的关联工作树持有 index 与 HEAD 锁，防止并发 `git switch` 先写 index 和文件后因 HEAD 锁失败。已被关联工作树检出的分支拒绝改名。[Core 入口](../../../src-tauri/core/src/application/branch_rename.rs)

分支配置先在副本中移动，保留上游和多值项。发布失败时按引用与 reflog 的归属恢复已执行的步骤，无法完整恢复时保留原提交的恢复引用和 reflog 副本。独立回放覆盖松散和打包引用的双向父子改名、外部更新源或创建目标、重建源分支与追加日志、主和关联工作树的并发切换，以及配置发布失败后的回滚。Native Rename 和 Tracking 对话框尚待接入。[reflog 恢复](../../../src-tauri/core/src/application/branch_rename/reflog.rs)

补测 Linux 原版弹窗的初始 Enter。Rename 在预填原名时会显示内联重名错误，Tracking 会保持确认框打开。两条路径的引用、index 与预览数据库保持原值。[Rename 初始 Enter](linux-local-branch-metadata-baseline/tauri-rename-default-enter.png) · [Tracking 初始 Enter](linux-local-branch-metadata-baseline/tauri-tracking-default-enter.png)

## 第一百零二步 · GPUI Rename 和 Tracking 弹窗

本地分支右键菜单接入 Rename 与 Tracking。Rename 打开时聚焦并预填完整分支名，原名按 Enter 显示内联重名错误，Tab 后按 Enter 取消。Linux 两端核对取消、重名后编辑重试、重命名保留提交和上游。通过辅助功能切换到 Beacon 时关闭 Atlas 弹窗，并保留 Beacon 焦点。远程菜单和文件菜单相互替换及焦点恢复回归通过。[Rename 默认状态](linux-local-branch-metadata/gpui-rename-default.png) · [重名错误](linux-local-branch-metadata/gpui-rename-existing-error.png)

Tracking 提供已被侧栏隐藏的远程引用、方向键和前缀搜索。列表展开时 Tab 与 Shift+Tab 留在列表内，Esc 或点击外部只收起当前列表。保留已有本地上游的确认与明确选择 No upstream 对应不同写入。独立回放验证直接确认保留 `main`，明确清除后两个配置项均移除。本地与远程分支同名时，仅主动选择远程项才切换跟踪目标。正常回放核对 Atlas 的 HEAD 和 index、Beacon 的引用和工作树状态及预览数据库。[原版选项](linux-local-branch-metadata/tauri-tracking-options.png) · [GPUI 选项](linux-local-branch-metadata/gpui-tracking-options.png) · [本地上游](linux-local-branch-metadata/gpui-local-upstream.png)

Linux 1200 × 800 实测两端 Rename 常态、重名错误态和 Tracking 常态的面板背景上下边界及输入区背景边界一致。Tracking 选项背景相差 1 px，遮罩模糊、阴影、字形和重名错误行内换行仍有差异。本地菜单当前还包含 Checkout 和 Copy Branch Name，其他操作和 macOS、Windows 对照待后续交付。[双端记录与像素位置](linux-local-branch-metadata/result.json)

## 第一百零三步 · 原版 New Branch 和 Delete 基准

在 Linux v0.12.2 从未检出的 `feature/localize` 打开 New Branch。输入框初始聚焦且为空，按 Enter 保持弹窗。改填名称后按 Esc 会取消，提交已存在的 `main` 会显示内联错误。改填 `feature/created-replay` 后成功创建，分支指向触发行的提交，HEAD 保持原值。[初始弹窗](linux-branch-create-delete-baseline/tauri-new-branch-default.png) · [重名错误](linux-branch-create-delete-baseline/tauri-new-branch-duplicate-error.png)

Delete 初始 Enter 保持弹窗，Esc 保留引用。无远程对应分支时复选框禁用，确认只删除本地引用。存在远程对应分支时复选框默认未勾选。勾选后确认，回放验证本地与测试远端的对应引用都被删除，其他远端分支、Atlas 的 HEAD、index 和工作树，以及 Beacon 与预览数据库保持原值。[无对应分支](linux-branch-create-delete-baseline/tauri-delete-local-only-default.png) · [远程选项](linux-branch-create-delete-baseline/tauri-delete-remote-controlled.png) · [回放结果](linux-branch-create-delete-baseline/result.json)

## 第一百零四步 · GPUI New Branch

本地分支右键菜单的 New Branch 使用触发行显示的提交和显式仓库。弹窗使用空白聚焦输入框，空值按 Enter 保持弹窗，Esc 取消。重名错误保留输入，可修改后重试。Linux 回放在弹窗打开后移动触发行的引用，创建仍使用原来显示的提交，Atlas 的 HEAD、index 和工作树、Beacon 和预览数据库保持原值。[原版](linux-branch-create-delete-baseline/tauri-new-branch-default.png) · [GPUI](linux-branch-create/gpui-new-branch-default.png) · [重名错误](linux-branch-create/gpui-new-branch-duplicate-error.png)

Core 在 Git 的目标引用锁内要求目标不存在。独立进程抢先创建普通或符号引用时，新建操作失败，抢先写入的引用和 reflog 保持原值。已打包重名和目标锁被占用也会拒绝创建。通过辅助功能在提交创建后切换到 Beacon，成功与失败两条路径均保留 Beacon 焦点，写入与提示仍归属原仓库。[创建用例](../../../src-tauri/core/src/application/branch_create.rs) · [并发回放结果](linux-branch-create/result.json)

在 Linux 1200 × 800 默认窗口中，两端面板与输入区背景上下边界、确认按钮上下边界和填色一致。输入焦点边框上下边界各相差 1 px，遮罩模糊、字形和错误换行仍有差异。GPUI Delete 以及 macOS、Windows 的 New Branch 对照待后续交付。[创建完成](linux-branch-create/gpui-new-branch-notice.png)

## 第一百零五步 · 本地 Delete 的 Core 写入保护

Delete 的准备结果固定仓库、分支和原引用值。提交时持有 Git 的目标引用、HEAD 与 index 锁，保护主工作树和已登记的关联工作树。检查同时覆盖符号引用链、正在登记的工作树、rebase、bisect，以及 `rebase --update-refs` 将更新的分支。独立 Git 回放覆盖主和关联工作树的 18 项操作保留用例。Linux v0.12.2 原版删除关联工作树正在使用的分支后，那个工作树的 HEAD 无法解析。[原版结果](linux-branch-delete-core/tauri-delete-occupied-outcome.png) · [Core 入口](../../../src-tauri/core/src/application/branch_delete.rs)

删除期间保留原提交的临时恢复引用和 reflog。如果删除时完成了新的工作树登记，复核会尝试恢复原引用。如果第三方已重建同名分支，保留外部引用和日志，并在错误中给出原提交的恢复引用。普通成功删除确认目标仍为空且日志仍为原值后，清理旧日志。原版保留的分支配置也保留。[回放记录](linux-branch-delete-core/result.json)

外部 Git 仍可在验证分支存在后、创建工作树登记目录前暂停。此时 `git branch -D` 也会成功，随后恢复运行的 `git worktree add --no-checkout` 可以留下悬空 HEAD。该进程在登记目录出现前没有可供复核的 Git 文件。此步交付本地 Core，GPUI 删除弹窗和远端删除仍待接入。[Git 竞态记录](linux-branch-delete-core/result.json)

## 第一百零六步 · 文件远端 Delete 的仓库和引用校验

文件远端计划记录所选仓库、实际 push 目的地的文件身份和对应分支的跟踪提交。相对地址按所选工作树解析，文件 URL 先保留原始路径成分，再解析符号链接和父目录。写入持目标引用锁时复核目的地身份和分支提交。不同的 fetch 与 push 地址、同路径的替换裸库，以及外部更新的远端提交均有回归覆盖。[Core 入口](../../../src-tauri/core/src/application/branch_delete/remote.rs)

只有 fetch refspec 能明确对应到正在删除的远端分支时才生成计划。写入前复核映射和地址，删除成功后也只清理映射及提交仍匹配的远程跟踪引用。文件目标有明确的拒绝删除规则、隐藏引用配置、自定义接收命令或接收相关 hooks 时，Core 停止直接写入。[回归记录](linux-branch-delete-file-remote/result.json)

Linux 临时 Git 服务验证，网络端通过旧 OID 可以拒绝移动后的直接引用。Git 的 v0 通告未提供非 HEAD 符号引用的目标类型，服务端删除该别名时可能删除它指向的分支。文件远端 Core 已独立实现。GPUI 确认框与网络端删除仍待接入。[传输对照](linux-branch-delete-file-remote/result.json)

## 第一百零七步 · GPUI Delete 确认与回放

本地分支右键菜单已接入 Delete，当前分支的选项禁用。Linux 与 v0.12.2 双端验证初始 Enter 保持弹窗，Tab 依次聚焦关闭按钮、远端复选框、Cancel 和 Delete。Space 切换复选框，Shift+Tab 返回，Esc、关闭按钮和 Cancel 均保留引用。禁用的复选框从 Tab 顺序跳过。删除后焦点回到 Local，删除 detached HEAD 仓库最后一个本地分支后回到 Branches。[Tauri 键盘焦点](linux-branch-delete/tauri-tab-checkbox.png) · [GPUI 键盘焦点](linux-branch-delete/gpui-tab-checkbox.png) · [最后一个本地分支](linux-branch-delete/gpui-branches-heading-focused.png)

已验证本地删除、勾选后删除匹配的文件远端及 tracking ref、确认后本地引用被移动、同路径替换仓库，以及远端引用更新后的部分完成状态。先删除本地再处理文件远端。写入中切库时，部分完成记录仍归原仓库。受保护的本地引用保留，错误显示在弹窗中。远端在本地删除之后失败时，GPUI 关闭弹窗、刷新列表并报告部分完成，原版在该错误路径保留弹窗。[勾选文件远端](linux-branch-delete/gpui-file-option-checked.png) · [本地引用变更](linux-branch-delete/gpui-stale-local-error.png) · [切库后的操作记录](linux-branch-delete/gpui-history-partial.png)

默认 1200 × 800 测得两个内容块、红色确认按钮的填充范围和复选框焦点环的像素边界一致。遮罩、字形与抗锯齿仍有差异。已通过 Linux `make check`、GPUI 构建、Clippy 和 24 项单测。网络远端对应分支会禁用 GPUI 的远端复选框，macOS、Windows 的 Delete 回放仍待执行。[回放与像素记录](linux-branch-delete/result.json)

## 第一百零八步 · 原版分支 New Tag 基准

在 Linux v0.12.2 从未检出的 `feature/localize` 右键打开 New Tag。弹窗标题使用该分支 tip 的短 SHA，只列出指向这个提交的标签。名称框初始聚焦，空名称按 Enter 保持弹窗，Esc 退出并保留引用。填写名称后按 Enter 得到 lightweight tag。Tab 从名称到可选说明，Enter 在说明框插入换行，点击 Create tag 得到保留两行说明的 annotated tag。[菜单](linux-branch-tag-baseline/tauri-empty-menu-tag.png) · [空列表](linux-branch-tag-baseline/tauri-initial-empty-state.png) · [多行说明](linux-branch-tag-baseline/tauri-multiline-annotation.png)

提交已有名称会把该标签移动到选中提交，原版无二次确认。列表行的删除按钮打开内层确认框，初始 Enter 与 Esc 不删除。显式点击 Delete 后回到标签管理器，只移除选中标签引用。回放核对了两种对象类型、目标提交与说明字节，Atlas 的 HEAD、index、工作树及 Beacon、预览数据库保持原值。[删除确认](linux-branch-tag-baseline/tauri-delete-confirmation.png) · [回到管理器](linux-branch-tag-baseline/tauri-returns-to-tag-manager.png) · [十项检查](linux-branch-tag-baseline/result.json)

## 第一百零九步 · 标签管理的 Core 仓库绑定

准备操作记录 Workspace、仓库、Git 目录身份、触发行的提交及打开时的标签引用。列表只返回指向该提交的现有标签。已存在且未变更的同名标签可移动，轻量与注释标签沿用 Git 对象格式，注释标签使用已有的身份配置。提交时在实际 Git 引用锁内核对旧值，符号标签的解析链持锁至写入结束。[Core 用例](../../../src-tauri/core/src/application/tag_management.rs)

Linux 定向回归覆盖切库、触发行移动、同名 packed tag 移动、两行注释、仅删除列表中的标签、二级符号标签和外部引用锁。写入时持有 packed-refs 锁，按 Git 规则拒绝标签为父路径或子路径的冲突，包括打开弹窗后才打包的引用。确认后新建标签、更新符号标签目标或写入指向同一提交的新注释对象均会拒绝旧操作。同路径替换成具有相同提交和标签的克隆也会拒绝。删除后只在标签仍不存在且旧 reflog 内容相同时清理日志。[回归用例](../../../src-tauri/core/src/application/use_cases.rs)

此步交付 Core。GPUI 的管理器、嵌套确认和双端回放在后续接入。

## 第一百一十步 · GPUI 分支标签管理器

本地分支右键的 New Tag 打开触发提交的标签管理器。Linux 双端用同一夹具验证名称框初始焦点、空输入 Enter、Tab 切到多行说明、Enter 换行、关闭与取消、两种标签对象、同名标签移动及内层确认。确认删除后返回管理器，只移除该标签。禁用了 Kit 在说明框用 Tab 缩进的默认行为，键盘关闭也在当前弹窗内完成。[初始焦点](linux-branch-tag/gpui-initial-empty-state.png) · [注释标签](linux-branch-tag/gpui-multiline-annotation.png) · [删除确认](linux-branch-tag/gpui-delete-initial-enter.png) · [返回管理器](linux-branch-tag/gpui-returns-to-tag-manager.png)

标签后台写入前移动触发行，再关闭弹窗并切到 Beacon，验证新标签仍指向 Atlas 原先显示的提交。另一次由外部 Git 在提交前创建同名标签，确认保留外部结果。两次均保持 Beacon 的数据和焦点，原仓库的提示没有出现在 Beacon。共用准备流程调整后，分支 Delete 的本地、文件远端、过期和部分完成回放均通过。[回放结果](linux-branch-tag/result.json)

在 Linux 1200 × 800 默认窗口中，空表单、多行说明、内层确认和返回管理器四个状态的面板与操作按钮填充上下边界一致。说明框拖动 88px 时，两个版本的底部按钮均从 y497 移到 y541。32 项长列表滚动时两端的固定按钮都在 y715–742。初始自动滚动位置仍有差异，最后一行标签文字的 y 坐标在原版为 615，在 GPUI 为 536。遮罩、字形和两个托管平台的实机对照待继续。[说明框拖动](linux-branch-tag/gpui-annotation-resized.png) · [Tauri 长列表](linux-branch-tag/tauri-long-list.png) · [GPUI 长列表](linux-branch-tag/gpui-long-list.png)

Linux 的 `make check`、GPUI 构建、Clippy 和 24 项单测通过。提交详情、History 右键菜单中的标签入口尚未接到这一管理器。

## 第一百一十一步 · 原版提交标签入口基准

Linux v0.12.2 在 History 右键一条未选中的提交时先选中该行。New Tag 位于 New Branch 下方，管理器随即显示触发行的短 SHA。另一条提交通过详情标题右侧的 More actions → Tag 打开同一管理器，标题使用详情所选提交。详情入口输入名称后按 Esc，标签与选中提交保持原样。[History 菜单](linux-commit-tag-baseline/tauri-history-menu.png) · [History 管理器](linux-commit-tag-baseline/tauri-history-tag-open.png) · [详情菜单](linux-commit-tag-baseline/tauri-details-menu.png) · [详情管理器](linux-commit-tag-baseline/tauri-details-tag-open.png)

从两处提交后，Git 分别读到 `from-history` 指向 Atlas checkpoint 310、`from-detail` 指向 Atlas checkpoint 311。Atlas 的 HEAD、index、工作树、Beacon 和原始预览数据库保持原值。1200 × 800 桌面下，两种菜单的入口坐标、创建通知和目标 OID 均已存证。[回放结果](linux-commit-tag-baseline/result.json)

## 第一百一十二步 · GPUI 提交标签入口

History 右键的 New Tag 和详情的 More actions → Tag 已复用标签管理器。Linux 用同一夹具核对了右键选中行、两条入口的目标提交、Esc 取消和实际写入。两端创建的标签分别指向 Atlas checkpoint 310 和 311。History 的 New Branch 也复用分支创建弹窗，回放创建的分支指向触发行。HEAD、index、工作树、Beacon 和预览数据库保持原值。[History 管理器](linux-commit-tag/gpui-history-tag-open.png) · [详情管理器](linux-commit-tag/gpui-details-tag-open.png) · [New Branch](linux-commit-tag/gpui-keyboard-new-branch-open.png)

Linux 实测 Enter 打开 More actions 并激活 Tag，Esc 恢复入口焦点。History 行用 Shift+F10 打开菜单，Tab 与方向键选择 New Tag，弹窗关闭后可在原行重开。独立审查后统一了可用状态与写入准备检查，关闭菜单时若触发行已移出虚拟列表则回到 History 列表。离开 History 会取消尚未完成的菜单操作准备，其他对话框出现时会清除旧菜单。若异步对话框打开前由菜单持有焦点，关闭该对话框后焦点仍可能丢失。[键盘详情菜单](linux-commit-tag/gpui-keyboard-more-menu.png) · [行菜单重开](linux-commit-tag/gpui-keyboard-row-popover-restored.png)

1200 × 800 窗口中，两种入口的空管理器确认按钮填充均为 y497–524。History 菜单两端均宽 196 px，GPUI 顶边高 1 px。详情菜单均宽 180 px，GPUI 顶边高 2 px、左边向右 1 px。剩余动作与分隔线尚待接入，菜单高度分别为原版 373 / 134 px 和 GPUI 93 / 51 px。标题栏的 Preview、Explain，以及遮罩、字形和 macOS、Windows 实机对照仍待补齐。Linux `make check`、GPUI 构建、Clippy、24 项单测和分支 New Tag 回归通过。[菜单与按钮像素记录](linux-commit-tag/result.json)

## 第一百一十三步 · 原版提交剪贴板基准

Linux v0.12.2 的 History 菜单底部有 Copy Commit SHA 与 Copy Commit Info。分别在 Atlas checkpoint 310 和 311 上右键，执行操作后状态栏显示 Copied，详情保留触发行。通过 X11 的 CLIPBOARD selection 读取实际文本，SHA 入口写入完整 40 位 OID，Info 入口依次写入完整 OID、作者、本地日期时间、空行和提交主题，末尾无换行。[原版菜单](linux-commit-copy-baseline/tauri-copy-sha-entry.png) · [复制后的状态栏](linux-commit-copy-baseline/tauri-copied-info.png)

1200 × 800、英文及 UTC 条件下，Info 的日期行为 `Date: 1/1/2024, 5:11:00 AM`。两次操作均保持引用、HEAD、index、工作树、Beacon 和预览数据库。已保存完整文本字节供同条件的 GPUI 回放使用，其他 locale 和系统剪贴板实机表现另行核对。[剪贴板内容与数据检查](linux-commit-copy-baseline/result.json)

## 第一百一十四步 · GPUI 提交剪贴板

History 右键菜单底部接入 Copy Commit SHA 与 Copy Commit Info。打开菜单时就保存触发行的复制文本，后续分页替换列表也能复制同一条提交。Linux 通过 X11 剪贴板读取两个版本实际写入的内容，完整 SHA 和五行 UTF-8 字节逐项一致。确认时间中的 AM 使用普通空格、主题后无换行。两条路径均保留触发行和 Git 数据，分支 Copy Branch Name 也通过剪贴板回归。[GPUI 菜单](linux-commit-copy/gpui-copy-sha-entry.png) · [复制后的状态栏](linux-commit-copy/gpui-copied-info.png) · [原始输出](linux-commit-copy/result.json)

1200 × 800 窗口中 GPUI 菜单宽 196 px、高 182 px，新分组的分隔线位于 y387。原版高 373 px，待接入剩余操作后再逐行对齐。Linux 的文件菜单、History 键盘及标签入口回归通过，`make check`、GPUI 构建、Clippy 和 24 项单测通过。其他 locale 及 macOS、Windows 的剪贴板实测待执行。

## 第一百一十五步 · 原版 Checkout Commit 基准

Linux v0.12.2 在 History 当前 HEAD 行禁用 Checkout Commit。Atlas 存在一处未提交改动时，选择另一条提交会打开确认框，显示 Cancel、Discard 和 Stash & switch。按 Esc 保留文件字节、index 和当前分支。[当前 HEAD 的菜单](linux-commit-checkout-baseline/tauri-head-checkout-disabled.png) · [有改动时的确认框](linux-commit-checkout-baseline/tauri-dirty-checkout-dialog.png)

恢复干净工作树后，从同一行执行 Checkout Commit，进入指向 Atlas checkpoint 310 的 detached HEAD。Git 确认工作树干净、原分支和标签引用保持原值，Beacon 及预览数据库也保持原值。Discard、Stash & switch 和阻止切换的状态需分别回放，GPUI 入口待接入。[切换完成](linux-commit-checkout-baseline/tauri-checked-out-detached.png) · [Git 验证结果](linux-commit-checkout-baseline/result.json)

## 第一百一十六步 · 原版 Checkout Commit 的改动处理

三个独立 Linux v0.12.2 夹具均验证确认框初始 Enter 保持弹窗及改动。点击 Discard 后，HEAD 指向触发行，工作树与目标树一致。对未跟踪文件执行 Stash & switch 时，目标提交检出后原文件字节得到恢复，stash 列表为空。分支和标签、Beacon 及预览数据库保持原值。[初始 Enter](linux-commit-checkout-choices/tauri-dirty-initial-enter-keeps-dialog.png) · [Discard](linux-commit-checkout-choices/tauri-discard-result.png) · [Stash & switch](linux-commit-checkout-choices/tauri-stash-result.png)

修改 README 的测试夹具在目标提交处发生冲突。原版仍显示已恢复 stash，Git 实际记录 README 为 `UU`，index 有阶段 1、2、3，工作树有冲突标记和用户改动，stash 列表为空。后续 GPUI 回放需同时检查通知、冲突状态和备份去向。合并、rebase 阻止切换的原版实机对照仍待补齐。[冲突时的原版通知](linux-commit-checkout-choices/tauri-conflict-result.png) · [Git 与界面记录](linux-commit-checkout-choices/result.json)

## 第一百一十七步 · 指定提交 Checkout 的 Core

准备阶段固定 Workspace、仓库、Git 目录及工作树身份，以及完整目标 OID、原 HEAD 和待确认的改动。写入持有 Git 的 HEAD、源引用链、index 和 HEAD reflog 锁。持锁后重新核对目录和内容，切换标签也继续处理触发操作的原仓库。目标以 detached HEAD 发布。reflog 沿用原版的符号源名称或完整来源 OID 和完整目标 OID。已开始的写入继续核对最初打开的 Git 目录和工作树，避免注册路径在操作中改指后把写入或回滚转移到其他仓库。[Core 实现](../../../src-tauri/core/src/application/branch_checkout.rs)

定向回归核对切库、同路径克隆替换、符号引用链、HEAD、index 和 reflog 锁争用、同长度改动、无冲突恢复及 Discard。发生冲突时，目标提交保持已检出，index 保留冲突，恢复 stash 仍包含原文件字节。原版在同场景下提示成功并移除 stash。没有初始提交的工作树存在改动时，准备阶段返回脏工作树错误，避免进入无法创建备份的确认流程。[回归用例](../../../src-tauri/core/src/application/use_cases.rs)

Linux 的 33 项 checkout 定向测试、项目全量检查及 GPUI 编译检查通过。操作中对物理目录的外部替换无法通过基于路径的 Git 接口完全原子化，现有身份检查覆盖准备、写入和恢复的关键边界。GPUI 的 History 菜单与弹窗接入在后续步骤交付。

## 第一百一十八步 · 原版 Checkout Commit 对进行中操作的处理

Linux v0.12.2 下，从实际 `git merge --no-commit --no-ff` 暂停的 Atlas 选择历史提交，原版显示 Cannot switch 和合并尚未结束的说明。Esc 关闭后，MERGE_HEAD、HEAD、分支和标签、index、工作树均保留原值。[原版合并提示](linux-commit-checkout-operations/tauri-merge-checkout-blocked.png)

外部 Git 的交互式 rebase 在 edit 处暂停时，原版允许检出 Atlas checkpoint 310。实际 HEAD 与 index 随之改变，rebase-merge 的 stopped-sha 与分支和标签保持原值，状态栏显示切换成功。两组回放均保留 Beacon 和预览数据库。本组只覆盖外部 Git 暂停，应用内创建的 rebase 暂停尚待独立回放。GPUI 将沿用 Core 对进行中 rebase 的保护。[外部 rebase 时的原版切换结果](linux-commit-checkout-operations/tauri-external-rebase-checkout.png) · [回放数据](linux-commit-checkout-operations/result.json)

## 第一百一十九步 · GPUI History Checkout Commit

History 右键菜单已接入 Checkout Commit，并禁用当前 HEAD 行。Linux 回放涵盖 Esc 与键盘 Cancel、初始 Enter 保持确认、从干净工作树检出目标提交、Discard 和 Stash & switch。键盘测试从触发行打开菜单，确认切换后仍可在原行按 Shift+F10 重开。通过辅助功能切到 Beacon 时，Atlas 的确认框关闭，焦点留在 Beacon，两个仓库和 index 均保留原值。分支侧栏的鼠标与键盘 checkout 回归通过。[切库与焦点](linux-commit-checkout/gpui-repo-switch-keeps-focus.png) · [当前 HEAD](linux-commit-checkout/gpui-head-checkout-disabled.png) · [键盘确认](linux-commit-checkout/gpui-keyboard-initial-enter.png) · [切换后焦点](linux-commit-checkout/gpui-keyboard-focus-after-checkout.png)

两端都在测试夹具中检出预期 OID。GPUI 的 stash 冲突提示保留备份，工作树和 index 留下冲突供处理，备份包含原改动，Operation history 把 Atlas Checkout Commit 记为部分完成。合并与外部 rebase 均阻止切换，保留操作标记、HEAD、index 及工作树。保留冲突备份和拦截外部 rebase 是与 v0.12.2 的两项行为差异。[stash 冲突](linux-commit-checkout/gpui-conflict-result.png) · [部分完成记录](linux-commit-checkout/gpui-partial-operation-record.png) · [外部 rebase 提示](linux-commit-checkout/gpui-rebase-checkout-blocked.png)

在 1200 × 800 的 Linux 窗口中，双端脏工作树确认框和合并拦截提示的填充边界相同，确认按钮高度均为 28 px。Discard 和 Stash & switch 按钮的相邻边缘相差 1 px，合并提示的 Close 按钮填充范围一致。字形、模糊遮罩和未接入操作的菜单高度仍有差异。此回放覆盖第一批加载的 History 行，更早的行在重新取第一页时仍可能失去焦点。macOS、Windows 实机对照待补。Linux 的 `make check`、GPUI 构建、Clippy 和 24 项原生单测通过。[双端像素与回放数据](linux-commit-checkout/result.json)

## 第一百二十步 · 原版 Reset to Here 基准

在 Linux v0.12.2 的 History 右键选择 Reset 'main' to Here。确认框标题带分支名和触发行的短 SHA，正文说明 hard reset 与 reflog。夹具同时有已暂存、未暂存和未跟踪文件。初始 Enter 保留确认框，按 Esc 退出后，分支和标签、index、工作树以及三个测试文件的字节均保持原值。[原版菜单](linux-commit-reset-baseline/tauri-reset-menu.png) · [初始 Enter](linux-commit-reset-baseline/tauri-initial-enter-keeps-reset.png)

显式点击 Reset — discard changes 后，HEAD 仍绑定 `main`，分支指向 Atlas checkpoint 310。index 和已跟踪文件与目标树一致，本夹具中无路径冲突的未跟踪文件保留原字节。HEAD reflog 记录完整目标 OID，Beacon 与预览数据库保持原值。此步交付原版常规路径证据，detached HEAD 禁用态和 GPUI 入口仍待验证。[完成状态](linux-commit-reset-baseline/tauri-reset-success.png) · [Git 结果](linux-commit-reset-baseline/result.json)

## 第一百二十一步 · 原版 detached HEAD 的 Reset 禁用态

Linux v0.12.2 在已打开 History 的 Atlas 上切到 detached HEAD 后，右键另一条提交时，菜单里的 Reset 'HEAD' to Here 置灰。点击禁用项后，菜单保持打开且没有确认框。Esc 关闭菜单，detached HEAD、分支和标签、index、工作树、Beacon 及预览数据库保持原值。[禁用项](linux-commit-reset-baseline/tauri-detached-reset-disabled.png) · [点击后的菜单](linux-commit-reset-baseline/tauri-disabled-click-keeps-menu.png) · [回放结果](linux-commit-reset-baseline/result.json)

## 第一百二十二步 · 按确认内容执行 Reset 的 Core

重置计划固定 Workspace、仓库与 Git 目录、工作树、当前分支、原 HEAD、目标 OID，以及会受影响的改动。写入前持有 HEAD、分支、index 和 reflog 锁，并复核所选仓库和改动字节。临时 index 对齐目标树后才发布分支，HEAD 继续绑定原分支，HEAD 和分支 reflog 均写入完整目标 OID。写入前为可能丢弃的内容创建临时备份，成功后只清理本次备份。[Core 入口](../../../src-tauri/core/src/application/branch_checkout/reset.rs)

测试核对切库、Git 锁争用、确认后同长度改动、暂存重命名后重建原路径，以及无冲突的未跟踪文件和嵌套仓库。重置复用分支删除的关联工作树保护，锁定其他 HEAD 和 index，跟踪共享与各工作树私有的符号引用，也检查 rebase、bisect 和正在登记的工作树。无法可靠解析的文件系统符号链接、不同拼写指向同一路径的内容，以及正在进行的 Git 操作会拦截重置。Linux 用例实测了符号链接形式的 HEAD 和大小写不同但指向不同文件的路径。大小写折叠文件系统仍需在 macOS、Windows 实机验证。[工作树保护](../../../src-tauri/core/src/application/branch_delete.rs) · [定向测试](../../../src-tauri/core/src/application/use_cases.rs)

本步交付共享 Core。History 菜单、确认框及回放在后续接入。原版在 detached HEAD 下的禁用行为已单独记录。

## 第一百二十三步 · 原版合并期间的 Reset to Here

Linux v0.12.2 中，使用 `git merge --no-commit --no-ff` 将 Atlas 停在合并提交前。History 的 Reset to Here 仍打开常规 hard reset 确认框。点击 Reset — discard changes 后，`main` 移到 Atlas checkpoint 310，index 与目标提交树一致，MERGE_HEAD 被移除。Beacon 与预览数据库保留原值。GPUI Core 的保护会拦截进行中的合并并保留其状态，后续原生入口继续对照这项差异。[原版确认](linux-commit-reset-merge/tauri-reset-while-merging-confirmation.png) · [完成状态](linux-commit-reset-merge/tauri-reset-while-merging-result.png) · [回放数据](linux-commit-reset-merge/result.json)

## 第一百二十四步 · GPUI History Reset to Here

History 菜单显示所选仓库的分支名，detached HEAD 显示禁用的 Reset 'HEAD' to Here。普通路径的 Linux 双端回放覆盖初始 Enter、Esc 和显式确认。GPUI 也通过键盘 Cancel、键盘激活红色确认按钮，以及通过辅助功能切库时关闭旧确认框并保留 Beacon 焦点。实际重置仍绑定 `main`，目标与原版一致，index 与目标树一致，非冲突未跟踪文件保留字节，HEAD reflog 记录完整目标 OID。[菜单](linux-commit-reset/gpui-reset-menu.png) · [确认框](linux-commit-reset/gpui-reset-initial-enter.png) · [重置后](linux-commit-reset/gpui-reset-success.png) · [切库后](linux-commit-reset/gpui-repo-switch-keeps-focus.png)

当确认后出现同长度新编辑时，GPUI 保留新内容、index 和分支，关闭过期确认并在状态栏提示重新打开。合并中触发 Reset 会提示当前操作仍在进行，MERGE_HEAD、HEAD 和 index 保留原值。原版在明确确认后结束合并。这两项是已记录的行为差异。[过期确认](linux-commit-reset/gpui-stale-confirmation-error.png) · [合并拦截](linux-commit-reset/gpui-merge-blocked.png) · [detached HEAD](linux-commit-reset/gpui-detached-disabled.png)

在 1200 × 800 的 Linux 窗口，双端确认框、红色确认按钮与 Cancel 悬停态的填充边界和颜色均一致。文字栅格化、模糊遮罩和完整菜单高度仍有差异。History 的键盘 checkout、提交和分支剪贴板、文件菜单回归通过，`make check`、GPUI 构建、Clippy 和 24 项原生测试均通过。macOS 和 Windows 的 Reset 回放待执行。[回放及像素记录](linux-commit-reset/result.json)

## 第一百二十五步 · 原版 Cherry-pick 双入口基准

Linux v0.12.2 在 History 右键选中 Pick treeline fixture，Cherry-pick Commit 打开显示该提交和主题的确认框。初始 Enter 保留确认框。Esc 后，引用、index 和工作树均保持原值。重新打开并明确确认，第一条提交被应用到当前分支。选择 Pick shoreline fixture 后，提交详情的 More actions → Cherry-pick 打开另一条提交的确认框。[History 菜单](linux-cherry-pick-baseline/tauri-history-entry-cherry.png) · [History 初始 Enter](linux-cherry-pick-baseline/tauri-initial-enter-keeps-cherry.png) · [详情菜单](linux-cherry-pick-baseline/tauri-detail-entry-cherry.png) · [详情确认](linux-cherry-pick-baseline/tauri-details-confirmation.png)

两个入口生成的提交依次连接到 Atlas 原 HEAD，并分别应用预期文件字节。作者姓名和邮箱与源提交一致。HEAD 继续绑定 `main`，源分支、Beacon 和预览数据库保持原值。此组基准覆盖干净工作树，脏工作树和冲突状态在后续独立核对。[成功状态](linux-cherry-pick-baseline/tauri-details-success.png) · [源 OID 与父链](linux-cherry-pick-baseline/result.json)

## 第一百二十六步 · 原版 Cherry-pick 拒绝和冲突

在 Linux v0.12.2 的 History 中，Atlas 的 `README.md` 只有暂存改动时，点击 Cherry-pick 后确认框仍打开。按 Esc 关闭后，状态栏提示先提交或 stash 改动。当前分支和所有引用、暂存条目、工作树字节均保持原值，未创建目标提交或 Cherry-pick 状态。[拒绝后的确认框](linux-cherry-pick-errors/tauri-dirty-cherry-dialog-remains.png) · [Esc 后的提示](linux-cherry-pick-errors/tauri-dirty-cherry-notice.png)

另一份干净夹具中，源提交与当前分支分别改写同一份 `README.md` 的首行。Cherry-pick 发生冲突，确认框仍打开，按 Esc 后状态栏列出 `README.md`。源引用和当前分支未移动，暂存条目和文件内容恢复为操作前状态，未留下 `CHERRY_PICK_HEAD` 或 `MERGE_MSG`。两个场景中，Beacon 和预览数据库均保持原值。本步记录原版行为，后续对照 GPUI 同组操作。[冲突后的确认框](linux-cherry-pick-errors/tauri-conflict-cherry-dialog-remains.png) · [Esc 后的冲突路径](linux-cherry-pick-errors/tauri-conflict-cherry-notice.png) · [回放数据](linux-cherry-pick-errors/result.json)

## 第一百二十七步 · 原版 Cherry-pick 的 detached HEAD 和空应用

Linux v0.12.2 的 detached HEAD 仍可从 History 打开 Cherry-pick 确认框。确认后，新提交的父提交是操作前的 detached HEAD，HEAD 指向新提交并保持 detached。预期文件内容已写入，工作树干净，源分支及本地和远端引用保留原 OID。状态栏仍使用 “onto the current branch” 文案。[确认框](linux-cherry-pick-edge-cases/tauri-detached-cherry-confirmation.png) · [成功状态](linux-cherry-pick-edge-cases/tauri-detached-cherry-success.png)

当当前分支已由另一个 OID 引入同样的文件内容时，选中原源提交执行 Cherry-pick，确认框仍打开。按 Esc 后状态栏提示该操作没有产生改动。HEAD、分支引用和暂存条目均保持原值，工作树仍干净。两个场景都未留下 Cherry-pick 状态，Beacon 和预览数据库均保持原值。[确认框中的源 OID](linux-cherry-pick-edge-cases/tauri-no-op-cherry-dialog-remains.png) · [空应用提示](linux-cherry-pick-edge-cases/tauri-no-op-cherry-notice.png) · [回放数据](linux-cherry-pick-edge-cases/result.json)

## 第一百二十八步 · 共享 Core 执行 Cherry-pick

确认计划绑定所选 Workspace、仓库、Git 目录、工作树、源提交和当前 HEAD。普通分支、linked worktree 中的当前分支及 detached HEAD 均可作为目标。提交复用源作者和原提交信息，添加来源 OID，并与原版一样写入 `commit: <subject>` 格式的 reflog。暂存区或工作树存在改动时拒绝执行。冲突在内存计算阶段返回路径，空应用返回原版错误。两种情况的索引和工作树均保持原值。[Core 入口](../../../src-tauri/core/src/application/branch_checkout/commit_rewrite.rs)

执行阶段持有 HEAD、分支、索引和 reflog 锁，复核当前目标、关联工作树和 Git 操作状态。存在尚未完成的合并或 CLI sequencer 时会拦截并保留操作状态。只有现有 gitlink 的 OID 更新时，超项目提交和索引记录新的指针，子模块的 HEAD 和文件保持原值。普通文件和 gitlink 同时变更时也通过了该夹具。[Core 定向测试](../../../src-tauri/core/src/application/use_cases.rs)

Linux 在文件大小上限下实测 reflog 部分写入，验证恢复后两个日志、索引、HEAD 和工作树与操作前一致。恢复逻辑会检查受影响路径，遇到无法安全判定归属的部分内容时报告具体路径。Core 会拦截元数据路径中的符号链接，以及可能覆盖现有内容的大小写路径别名。大小写折叠文件系统上的同名重命名还需与原版同机对照。本步交付 Core，两个 GPUI 入口及桌面回放在后续接入。

## 第一百二十九步 · GPUI Cherry-pick 双入口

History 右键与提交详情 More actions 均使用菜单打开时记录的源 OID 和主题。Linux 双入口回放先从 History 应用 treeline，再从 More actions 应用 shoreline。按初始 Enter 会保留确认框，Esc 和键盘 Cancel 保留原来的 Git 状态，键盘移到确认按钮后按 Enter 可执行。两个新提交均保留源作者和来源 OID，并依次连接到 Atlas 原 HEAD。Beacon 和预览数据库保持原值。[History 确认框](linux-cherry-pick-gpui/gpui-initial-enter-keeps-cherry.png) · [键盘取消](linux-cherry-pick-gpui/gpui-history-keyboard-cancelled.png) · [详情菜单](linux-cherry-pick-gpui/gpui-detail-entry-cherry.png) · [两次执行结果](linux-cherry-pick-gpui/result.json)

History 在暂存区有改动、内容冲突或重复应用时保留确认框，Esc 后可看到状态栏错误。补测原版与 GPUI 的 More actions，暂存区拒绝时两端都自动关闭确认框，并给出相同错误。回放核对了当前分支、索引、工作树和 Cherry-pick 状态。detached HEAD 可创建提交并保持分离。外部推进 HEAD 后，GPUI 关闭过期确认框并提示重新打开，保留外部提交。[History 拒绝](linux-cherry-pick-gpui/gpui-dirty-cherry-dialog-remains.png) · [原版 More actions 拒绝](linux-cherry-pick-gpui/tauri-more-dirty-notice.png) · [GPUI More actions 拒绝](linux-cherry-pick-gpui/gpui-more-dirty-notice.png) · [冲突](linux-cherry-pick-gpui/gpui-conflict-cherry-notice.png) · [旧确认](linux-cherry-pick-gpui/gpui-stale-cherry-notice.png)

在 1200 × 800 下，确认框底色、主按钮默认与悬停填充、取消按钮边框的颜色和边界均一致。文字栅格化、模糊遮罩及菜单整体布局仍待对齐，Revert 入口待接入。Linux `make check`、GPUI 构建、Clippy 和 24 项原生单测通过。macOS 和 Windows 的 Cherry-pick 桌面回放待执行。[测量和回放记录](linux-cherry-pick-gpui/result.json)

## 第一百三十步 · 原版 Revert 双入口基准

Linux v0.12.2 在 History 右键选择 Revert Commit 后显示所选提交的短 OID、主题和红色确认按钮。初始 Enter 保留确认框，Esc 保留分支引用、暂存条目和两个夹具文件的原始字节。再次打开并确认后，treeline 的文件被撤销。提交详情的 More actions → Revert 可撤销另一条 shoreline 提交。[History 菜单](linux-revert-baseline/tauri-history-entry-revert.png) · [初始 Enter](linux-revert-baseline/tauri-initial-enter-keeps-revert.png) · [详情菜单](linux-revert-baseline/tauri-detail-entry-revert.png) · [详情确认](linux-revert-baseline/tauri-details-confirmation.png)

两个 Revert 提交依次连接到操作前的 Atlas HEAD，并使用仓库配置的提交者身份。每个提交信息均引用各自正确的源 OID。两次操作后 `main` 仍为当前分支，索引与最终提交树一致，工作树干净，且未留下 `REVERT_HEAD` 或 `MERGE_MSG`。其他 Atlas 引用、Beacon 和预览数据库均保持原值。本组基准覆盖干净工作树的两条成功路径。[成功状态](linux-revert-baseline/tauri-details-success.png) · [源 OID 与父链](linux-revert-baseline/result.json)

## 第一百三十一步 · 原版 Revert 冲突与暂存改动拒绝

Linux v0.12.2 中，撤销 Atlas 一条修改了 `README.md` 首行的提交时，较新的修改与撤销内容发生冲突。History 右键入口保留确认框，按 Esc 后状态栏显示受影响的 `README.md`。操作前后的 HEAD、分支引用、索引和工作树字节一致，工作树仍干净。[冲突后的确认框](linux-revert-errors/tauri-conflict-dialog-remains.png) · [冲突状态栏](linux-revert-errors/tauri-conflict-dismissed.png)

存在暂存改动时，More actions 的 Revert 会自动关闭确认框并提示先提交或 stash 改动。暂存条目和文件内容保留原值。两个场景均未留下 `REVERT_HEAD` 或 `MERGE_MSG`，Beacon 与预览数据库均保持原值。[More actions 确认框](linux-revert-errors/tauri-dirty-more-confirmation.png) · [自动关闭后的状态栏](linux-revert-errors/tauri-dirty-more-dismissed.png) · [回放数据](linux-revert-errors/result.json)

## 第一百三十二步 · 原版 Revert 的 detached HEAD、重复撤销与父提交限制

Linux v0.12.2 在 detached HEAD 上可通过 History 撤销提交。新提交的父提交是原 detached HEAD，HEAD 仍为分离状态，所有分支和标签引用保留原 OID。若当前分支已撤销同一改动，原版再次确认时仍创建一个新 Revert 提交，且新提交与父提交的树 OID 相同。两次操作均写入正确的来源 OID，退出后工作树干净。[detached HEAD 确认](linux-revert-edge-cases/tauri-detached-revert-confirmation.png) · [detached HEAD 结果](linux-revert-edge-cases/tauri-detached-revert-closed.png) · [重复撤销结果](linux-revert-edge-cases/tauri-no-op-revert-closed.png)

根提交和双父提交都可打开 History 的 Revert 确认框。确认后，根提交报告缺少第一个父提交，双父提交提示需使用显式反向 merge。两种错误都保留确认框，按 Esc 后可见状态栏提示。引用、索引和文件字节均保留原值。四个场景均未留下 Revert 状态，Beacon 与预览数据库保持原值。[根提交状态栏](linux-revert-edge-cases/tauri-root-revert-dismissed.png) · [双父提交状态栏](linux-revert-edge-cases/tauri-merge-revert-dismissed.png) · [回放数据](linux-revert-edge-cases/result.json)

## 第一百三十三步 · 共享 Core 执行 Revert

Revert 复用 Cherry-pick 的确认目标和写入流程。确认计划绑定 Workspace、仓库、工作树、源提交及当前 HEAD。计算阶段沿用原版反向三方 merge 和错误文案，发布阶段锁定引用、索引及 reflog。成功时使用仓库配置的提交者身份，并写入原版的标题和来源 OID。冲突、暂存改动、根提交及双父提交均保留操作前的 Git 状态。[共享执行入口](../../../src-tauri/core/src/application/branch_checkout/commit_rewrite.rs) · [原版计算与文案](../../../src-tauri/core/src/infrastructure/git/revert.rs)

普通分支和 detached HEAD 执行成功。重复撤销时创建新提交，树 OID 和原索引字节保持原值。Linux 文件大小限制测试覆盖修改树的 Cherry-pick 和空 Revert，核对发布失败后两个 reflog、索引、HEAD 及文件状态均恢复。符号分支别名会在准备阶段被拦截，待补齐原版对终端分支的解析行为。本步交付共享 Core，GPUI 的 Revert 入口在后续接入。[Core 测试](../../../src-tauri/core/src/application/use_cases.rs)

## 第一百三十四步 · GPUI Revert 双入口

History 右键和 More actions 都可使用菜单打开时记录的提交 OID 和主题发起 Revert。初始 Enter 保留确认框，Esc 与键盘 Cancel 保留 Git 状态，键盘移到红色确认按钮后按 Enter 可执行。两条成功路径按预期生成撤销提交，其父链、提交者、来源 OID 和索引均与基准语义一致。[History 菜单](linux-revert-gpui/gpui-history-entry-revert.png) · [键盘确认框](linux-revert-gpui/gpui-initial-enter-keeps-revert.png) · [详情菜单](linux-revert-gpui/gpui-detail-entry-revert.png) · [执行结果](linux-revert-gpui/gpui-details-success.png)

More actions 在暂存改动拒绝后自动关闭确认框。History 在冲突、根提交和双父提交失败时保留确认框，Esc 后显示与原版相同的错误详情。detached HEAD 可创建撤销提交，重复撤销仍创建树 OID 相同的新提交。外部推进 HEAD 后，GPUI 关闭过期确认并保留外部提交。[冲突](linux-revert-gpui/gpui-conflict-revert-dismissed.png) · [根提交](linux-revert-gpui/gpui-root-revert-dismissed.png) · [重复撤销](linux-revert-gpui/gpui-no-op-revert-closed.png) · [过期确认](linux-revert-gpui/gpui-stale-revert-dismissed.png)

Linux 1200 × 800 下，确认框底色、红色按钮默认与悬停填充、取消按钮边框的颜色和边界一致。补齐动作后的 History 菜单高度为 360 px，原版为 373 px。More actions 菜单高度为 127 px，原版为 134 px。菜单高度、文字栅格化和模糊遮罩仍待对齐。Linux `make check`、GPUI 构建、Clippy、24 项原生单测以及 Cherry-pick 双入口回归通过。macOS 和 Windows 的 Revert 桌面回放待执行。[像素、状态与父链记录](linux-revert-gpui/result.json)

## 第一百三十五步 · History 动作菜单几何对齐

Linux 1200 × 800 回放中，History 右键菜单两端均为 196 × 373 px，三个分隔线距菜单顶部均为 93、186、279 px。More actions 菜单两端均为 180 × 134 px，GPUI 的锚点间距和图标大小已按原版调整。本次截图中 History 菜单距原版垂直位置 1 px，分隔线右端多 1 px。More actions 菜单距原版水平、垂直位置各 1 px。文字栅格化和阴影仍有可见差异。[History 菜单](linux-history-menu-geometry/gpui-history-entry-revert.png) · [More actions 菜单](linux-history-menu-geometry/gpui-detail-entry-revert.png) · [像素测量](linux-history-menu-geometry/result.json)

History 用 Tab、方向键和 Enter 选中 Revert，再用键盘确认，实际生成了所选提交的撤销提交。Cherry-pick 双入口以及文件菜单的忽略和还原回归通过。Linux `make check`、GPUI 构建、Clippy 和 24 项原生单测通过。macOS 和 Windows 仍待同机对照。

## 第一百三十六步 · Cherry-pick 和 Revert 的跨平台桌面回放入口

桌面回放新增 `--commit-rewrite`，已纳入 macOS 和 Windows 的工作流矩阵。场景在各自的临时仓库中用 History 取消并执行 Cedar 的 Cherry-pick，再从 More actions 执行 Willow 的 Revert。回放核对初始 Enter 和 Esc 期间的 Git 状态、显式确认前的 HEAD、两个新提交的父链与作者、索引、Beacon 及预览数据库。两个应用的最终树还分别与 Cedar 的预期树比较。[回放脚本](commit_rewrite_replay.py) · [桌面工作流](../../../.github/workflows/gpui-desktop-replay.yml)

Linux 的 Tauri 和 GPUI 使用这套入口完整通过，最终树 OID 均为 `fb5e5f5b204ef4d2f27a4a3af2d5ac81bcbe3639`。macOS 和 Windows 的运行结果待回收。[Linux 回放数据](linux-commit-rewrite-matrix/result.json)

## 第一百三十七步 · History 动作菜单阴影

History 和 More actions 使用原版的两层 `shadow-modal` 参数。CSS 的模糊半径为 32 px 和 4 px，GPUI 按高斯标准差 16 px 和 2 px 绘制。Linux 1200 × 800，按菜单左侧和底部各九个距离采样，将打开前后的亮度变化与原版比较。History 的平均绝对亮度误差从 6.500 降至 0.222，More actions 从 6.444 降至 0.056。采样中仍有单点 1 级亮度差异。[History 阴影](linux-history-menu-shadows/gpui-history-entry-revert.png) · [More actions 阴影](linux-history-menu-shadows/gpui-detail-entry-revert.png) · [采样数据](linux-history-menu-shadows/result.json)

Linux 的 Revert 键盘操作、Revert 和 Cherry-pick 双入口回归通过，`make check`、GPUI 构建、Clippy 和 24 项原生单测通过。字体渲染、菜单锚点和跨平台像素对照继续验证。

## 第一百三十八步 · 原版分支别名写入基准

Linux v0.12.2 中，`HEAD → refs/heads/rewrite-alias → refs/heads/main` 时，History 与 More actions 均可执行 Cherry-pick 和 Revert。初始 Enter 后按 Esc 保留 Git 状态。两种操作均将新提交依次发布到末端分支，HEAD 和分支别名的符号引用仍指向原来的目标。HEAD 与末端分支新增相同的 reflog 记录，分支别名的 reflog 保留创建记录。GPUI 对此类分支的写入即将按基准处理。[Cherry-pick](linux-symbolic-rewrite-baseline/tauri-cherry-details-success.png) · [Revert](linux-symbolic-rewrite-baseline/tauri-revert-details-success.png) · [引用、父链及 reflog 数据](linux-symbolic-rewrite-baseline/result.json)

## 第一百三十九步 · GPUI 支持本地符号分支链

准备与执行阶段校验完整的本地分支指向链和末端 OID。Cherry-pick 与 Revert 锁定 HEAD、别名和末端分支，在末端分支创建提交。Linux 用双入口复测原版夹具，匹配 HEAD 与末端分支的两条 reflog 记录，保留别名指向及创建记录。定向测试覆盖同 OID 的外部重指、别名已有外部锁，以及另一个 worktree 正通过同一别名使用末端分支。[Cherry-pick](linux-symbolic-rewrite-gpui/gpui-cherry-details-success.png) · [Revert](linux-symbolic-rewrite-gpui/gpui-revert-details-success.png) · [引用和 reflog 数据](linux-symbolic-rewrite-gpui/result.json)

发布失败后的恢复持续持有 HEAD 与别名锁，重获末端分支锁后复核整条链。文件大小限制测试覆盖直接分支、符号分支及 detached HEAD 的 reflog 部分写入。Linux `make check`、GPUI 构建、Clippy、24 项原生单测以及非别名双端回放通过。[Core 实现](../../../src-tauri/core/src/application/branch_checkout/commit_rewrite.rs)

## 第一百四十步 · History 和 Stash 的图片 diff

GPUI 通过共享 Core 读取所选仓库中的 Git blob，显示 PNG、JPEG、GIF、WebP、BMP、ICO 和基础 SVG。超出 20 MiB 的版本显示原版提示。GIF、WebP 和 APNG 在尺寸、内存和帧数限制内播放。SVG 目前支持基本形状、渐变、文本和受限的内嵌位图，滤镜、裁切、遮罩和引用元素待补齐。切走 History 释放解码图片，返回时按原选中文件重载。[原生图片预览](../../../src-gpui/src/image_diff.rs) · [共享图片读取](../../../src-tauri/core/src/application/use_cases.rs)

Linux 1200 × 800 实机回放中，两端均将绿色旧图显示在左边、紫色新图显示在右边。新增和删除文件均出现对应标记，滚动可查看另一栏。两端对 Git LFS 指针显示读取失败，对 20 MiB 加 1 字节的 blob 显示超限。Stash 详情显示第三父提交中的橙色未跟踪图片，Esc 关闭详情。回放前后两份仓库的引用、索引和工作树状态一致，预览数据库字节保持一致。[History 原版](linux-image-blobs/tauri-history-modified.png) · [History GPUI](linux-image-blobs/gpui-history-modified.png) · [Stash 原版](linux-image-blobs/tauri-stash-added.png) · [Stash GPUI](linux-image-blobs/gpui-stash-added.png) · [回放数据](linux-image-blobs/result.json)

`make check`、GPUI 格式检查、构建、Clippy 和 27 项原生单测通过。下一步接入 Changes 的暂存、未暂存和工作树刷新。复杂 SVG、图片界面精确对照和 macOS、Windows 实机验收仍待完成。

## 第一百四十一步 · Changes 的图片 diff

Changes 根据所选分组解析版本。暂存侧比较 HEAD 和 index 的 blob，未暂存侧比较 index blob 和工作树文件，删除标记取自生成预览的同一次 Git diff。工作树读取限定在已打开的仓库目录内并检查文件类型。Linux 支持指向仓库内部的相对符号链接，绝对符号链接会显示无法预览。自动刷新时复用未变更的解码结果，只替换发生变化的图片。切走 Changes 或切换仓库时释放图片，重新进入时根据原选择重载。[版本读取](../../../src-gpui/src/image_diff.rs) · [Changes 请求归属](../../../src-gpui/src/repository.rs)

Linux 回放让 `picture.png` 同时出现在 Staged 和 Unstaged。两端分别显示绿 → 紫与紫 → 橙。将工作树 PNG 替换成同为 228 字节的蓝图后，两端刷新为紫 → 蓝，HEAD 和 index 的文件字节保持一致。未跟踪 BMP 显示新增，删除的 PNG 显示旧图及删除标记。[暂存](linux-image-worktree/gpui-staged.png) · [未暂存](linux-image-worktree/gpui-unstaged.png) · [外部修改后](linux-image-worktree/gpui-worktree-reloaded.png) · [双端回放数据](linux-image-worktree/result.json)

GPUI 从 Atlas 切到 Beacon 后不再显示 Atlas 的图片，返回 Atlas 后恢复原文件和未暂存分组。Linux 普通文本的单文件、多选、批量暂存与取消暂存双端回归通过，预览目录数据库保持一致。项目 `make check`、GPUI 格式检查、构建、Clippy 和 27 项原生单测通过。复杂 SVG 与三平台精确界面对照待验收。[切换 Beacon](linux-image-worktree/gpui-beacon-after-switch.png) · [恢复 Atlas](linux-image-worktree/gpui-atlas-restored.png)

## 第一百四十二步 · 交互式 rebase 基准与仓库绑定

Linux 原版在 `main` 上选择 `rebase-target`，按从旧到新显示 Maple、Poplar 两笔独立提交。焦点在第一行时用 Alt+Down 将 Poplar 移到前面。按 Esc 取消后，HEAD、分支引用和工作树状态一致。重新打开、重排并确认后，提交按 Poplar、Maple 的顺序生成。HEAD 仍在 `main`，最终文件树和上游引用一致，工作树干净，暂停文件不存在。[原版待办](linux-interactive-rebase-baseline/tauri-todo.png) · [键盘重排](linux-interactive-rebase-baseline/tauri-keyboard-reorder.png) · [执行后](linux-interactive-rebase-baseline/tauri-completed.png) · [回放数据](linux-interactive-rebase-baseline/result.json)

共享 Core 新增只读计划，按工作区和仓库 ID 固定工作树、当前引用链和上游引用链。准备入口接收侧栏本地分支，本地符号引用可以指向常见的本地分支、远程追踪分支和标签。计划从固定的提交 OID 计算待办，重验时识别同 OID 的分支切换、上游别名改指和浅克隆历史加深造成的待办变化。原版 Tauri 入口继续支持原有 revision 参数，Cherry-pick 和 Revert 复用同一引用链读取。后续接入 GPUI 确认与执行。[Core 计划](../../../src-tauri/core/src/application/branch_checkout/rebase.rs)

`make check`、GPUI 构建、Clippy 和 27 项原生单测通过。Core 定向测试还验证了不同仓库中的同名上游和指向 annotated tag 的本地别名。Linux Cherry-pick 和 Revert 双端回归的最终文件树 OID 一致，预览目录数据库保持一致。

## 第一百四十三步 · 计算交互式 rebase 的候选提交

Core 按确认顺序计算 Pick、Reword、Edit、Squash、Fixup 和 Drop。提交列表必须与计划里的 OID 一一对应。每笔回放用候选父树建立内存 index，并在临时工作目录中计算合并。测试验证跟踪的 `.gitattributes` 能从正确的父树决定合并或冲突。计算只向 Git 对象库写入候选对象，测试逐项核对 HEAD、index、配置、reflog、工作树和暂停文件。被 Git 忽略的工作树 `.gitattributes` 仍待对照。[候选回放](../../../src-tauri/core/src/infrastructure/git/interactive_rebase/replay.rs)

Linux 原版将第一笔设为 Edit 后暂停。Continue 把暂停时的暂存改动合入该笔提交，再回放余下提交并清理暂停文件。Discard pause 恢复变基前的 HEAD、引用和工作树。原版将第二笔设为 Squash 后报非快进错误，HEAD 已前移到第一笔，暂停文件仍在。候选计算按 Squash 与 Fixup 的合并语义生成提交，后续仍需接入受保护的分支发布和 GPUI 对话框。[原版暂停](linux-interactive-rebase-pause/tauri-continue-button.png) · [继续后](linux-interactive-rebase-pause/tauri-continued.png) · [丢弃后](linux-interactive-rebase-pause/tauri-discarded.png) · [Squash 错误](linux-interactive-rebase-pause/tauri-squash-error.png) · [回放数据](linux-interactive-rebase-pause/result.json)

`make check`、GPUI 构建、Clippy、27 项原生单测和 17 项交互式 rebase 定向测试通过。候选计算与旧入口完成的 Pick、Reword、Drop 流程对照了文件树、提交顺序、消息和签名。

## 第一百四十四步 · 交互式 rebase 回放忽略的合并属性

Linux 原版在 `.git/info/exclude` 忽略 `.gitattributes` 的情况下使用 `shared-rebase.txt merge=union`。同一行在上游和 topic 各有一次改动，合并后保留两边内容。候选回放对照了根目录和嵌套目录的普通忽略规则，同时验证候选 checkout 覆盖规则后，后续待办不会再使用旧文件。候选计算测试核对了原工作树和 HEAD。[原版待办](linux-interactive-rebase-ignored-attributes/tauri-single-todo.png) · [合并结果](linux-interactive-rebase-ignored-attributes/tauri-merged.png) · [回放数据](linux-interactive-rebase-ignored-attributes/result.json)

大小写折叠按工作树文件身份判断。Linux 对大小写别名的树查找进行了单测，真实折叠卷的桌面回放待验证。经符号链接读取属性以及折叠后出现歧义的属性暂时会给出中英文错误，仍待补齐原版行为。忽略规则可在不改变 Git 状态的情况下被外部修改，发布步骤还需重验规则。[候选属性读取](../../../src-tauri/core/src/infrastructure/git/interactive_rebase/replay/attributes.rs)

Linux `make check` 和 20 项交互式 rebase 定向测试通过，其中 417 项前端测试和 482 项 Core 测试通过。GPUI 格式检查、编译、Clippy 和 27 项原生单测通过。复核覆盖跟踪属性与忽略规则的覆盖顺序、大小写配置与卷行为不一致的情况，以及符号链接错误范围。

## 第一百四十五步 · 候选回放重验忽略的属性

计算结束前，Core 对照读取过的忽略规则内容及未找到的规则路径。工作树写入同字节数的新规则、移除旧规则或新增原先缺失的规则时，即使 Git 状态仍干净，旧候选也会被判定过期。回归用例覆盖三种变更并核对 HEAD。返回候选前同时重读工作树状态和两条引用链。此处重验覆盖候选计算期间，写回分支前仍需在发布流程中衔接校验。[属性重验及回归用例](../../../src-tauri/core/src/infrastructure/git/interactive_rebase/replay/attributes.rs) · [Core 确认入口](../../../src-tauri/core/src/application/branch_checkout/rebase.rs)

Linux `make check`、21 项交互式 rebase 定向测试、GPUI 构建、Clippy 和 27 项原生单测通过。候选销毁临时 merge 目录后仍可重验，代码复核同时核对了覆盖文件的读取顺序。

## 第一百四十六步 · 发布非暂停的交互式 rebase

Core 执行路径锁定确认时的 HEAD、目标分支和上游引用链。写入前重验仓库、index 状态和已读取的忽略属性。完成时复用 Cherry-pick 与 Revert 的安全 checkout、index 和 reflog 写入及错误恢复。新路径只发布最终提交和一条 reflog 记录。原版 Tauri 可以留下 reset 和各回放提交的中间 reflog 记录。目标路径与本地忽略文件冲突时沿用保护检查，原版在部分情形下会覆盖本地文件。[发布实现](../../../src-tauri/core/src/application/branch_checkout/commit_rewrite.rs) · [rebase 执行入口](../../../src-tauri/core/src/application/branch_checkout/rebase.rs)

用含当前分支别名、上游别名和独立 worktree 的夹具验证 Reword 与全部 Drop。上游引用被外部锁定时拒绝写入。上游通过别名检出在另一个 worktree 时可完成，另一工作树的 HEAD 与 index 保持原状态。冲突场景核对 HEAD、分支引用、index、工作树、reflog 及暂停文件。已有暂停文件也会拦截此路径。Edit 的持久化暂停、继续与丢弃，以及 GPUI 的交互式入口仍待接入。[Core 回归用例](../../../src-tauri/core/src/application/use_cases.rs)

Linux `make check`、23 项交互式 rebase 定向测试和 33 项确认写入定向测试通过。全量检查中 417 项前端测试和 485 项 Core 测试通过，2 项 Core 测试按项目配置跳过。GPUI 格式检查、构建、Clippy 和 27 项原生单测通过。

共享发布逻辑改动后，在 Linux 重新走完原版与 GPUI 的 Cherry-pick 和 Revert 桌面流程。取消操作保留 Git 状态，两端最终文件树均为 `fb5e5f5b204ef4d2f27a4a3af2d5ac81bcbe3639`，预览数据库字节一致。[双端回放数据](linux-rebase-publication-regression.json)

## 第一百四十七步 · Edit 暂停、继续与丢弃

Core 在写入工作树前安装 Edit 暂停标记。原版的 `upstream`、`remaining` 和 `original_head` 字段继续可读，附加数据绑定当前引用链和提交。Continue 在引用与 index 锁内将暂存修改合入候选，支持连续 Edit 及紧接 Edit 的 Fixup。Discard 恢复变基前的提交，并保留未跟踪文件。原版暂停记录缺少原始提交时保留仅清除标记的行为。[执行](../../../src-tauri/core/src/application/branch_checkout/rebase.rs) · [恢复入口](../../../src-tauri/core/src/application/branch_checkout/rebase/resume.rs)

Linux 测试覆盖外部持有分支锁、切到同 OID 的另一分支、标记安装冲突、reflog 写入失败及模拟工作树已写入而引用和 index 尚未写入的中断。中断后只移除已被 Git 跟踪的内容，归属不明的未跟踪文件保留。发布失败时只自动恢复已确认写入、且仍匹配目标原始字节和权限的路径。部分写入或并发保存导致无法自动恢复时保留原始文件副本，并在错误中给出备份路径。Unix 用例核对恢复前后的 `0700` 权限。[回归用例](../../../src-tauri/core/src/application/use_cases.rs) · [字节及权限恢复](../../../src-tauri/core/src/application/branch_checkout/commit_rewrite/paused_checkout.rs)

受影响路径的原始字节若无法从源 Git blob 无损恢复，当前执行会保留文件并拒绝写入。Linux 夹具验证了 Git 归一化的 CRLF 场景。真实进程中断遗留锁、旧版二进制跨版本恢复，以及 GPUI 界面入口待验证。

Linux `make check`、24 项交互式 rebase 定向测试、35 项确认写入定向测试及原字节与权限恢复测试通过。全量检查中 417 项前端测试和 489 项 Core 测试通过，2 项 Core 测试按项目配置跳过。GPUI 格式检查、构建、Clippy 和 27 项原生单测通过。

## 第一百四十八步 · GPUI 交互式 rebase 入口与暂停操作

本地非当前分支的右键菜单可发起交互式 rebase。待办按确认时的仓库和分支创建，支持鼠标拖动手柄和 Alt+方向键重排，提供 Pick、Reword、Edit、Squash、Fixup、Drop。Reword 和 Squash 可输入消息。Squash 留空沿用组合后的默认消息。当前工作树有未提交改动时 Start 禁用。Edit 暂停后，工作台显示绑定到该次暂停的 Continue 和 Discard。旧暂停的按钮遇到替换后的标记会过期。[菜单](linux-interactive-rebase-gpui/gpui-menu.png) · [待办](linux-interactive-rebase-gpui/gpui-todo.png) · [Continue](linux-interactive-rebase-gpui/gpui-continue-button.png)

Linux 1200 × 920 回放通过七个场景。Alt+Down 重排后按 Esc 保留 Git 状态，重新打开后拖动重排按 Poplar、Maple 的顺序写回。Reword 写入自定义消息，空消息 Squash 组合两条原消息。Fixup 合入文件并保留上一笔消息，Drop 丢弃所选提交和文件变化。Continue 合入 Edit 期间的暂存内容，Discard 恢复原 HEAD、引用和工作树。七个场景的预览数据库字节一致。[键盘重排](linux-interactive-rebase-gpui/gpui-keyboard-reorder.png) · [拖动重排](linux-interactive-rebase-gpui/gpui-drag-reorder.png) · [回放数据](linux-interactive-rebase-gpui/result.json)

Linux `make check`、GPUI 构建、Clippy 和 27 项原生单测通过。GPUI 目前在后台读取计划后打开对话框，原版打开后显示加载状态。原版的整行拖动、菜单其余分支操作及界面几何仍待补齐与对照。macOS 和 Windows 桌面验收待执行。[Tauri 基准](linux-interactive-rebase-baseline/result.json)

## 第一百四十九步 · GPUI 常规 rebase

本地非当前分支的右键菜单支持立即将当前分支 rebase 到所选上游。开始前核对两端的提交、工作树和浅历史边界。符号分支的菜单使用解析后的提交。发布期间持有相关引用、index 和浅历史的 Git 锁。冲突只显示提示，保留原 HEAD、index、reflog 和工作树。[GPUI 菜单](linux-regular-rebase/gpui-menu.png) · [Core 执行](../../../src-tauri/core/src/application/branch_checkout/rebase/regular.rs)

Linux 在 1200 × 920 窗口回放原版与 GPUI。快进和分叉重放分别得出相同的文件树，分叉重放保留原提交主题。冲突、未提交改动及已有上游提交三组提示与 Git 状态一致，GPUI 冲突回放同时核对了 index 原始字节。五组预览数据库字节保持一致。[快进结果](linux-regular-rebase/gpui-fast-forward.png) · [原版冲突提示](linux-regular-rebase/tauri-conflict.png) · [GPUI 冲突提示](linux-regular-rebase/gpui-conflict.png) · [双端回放数据](linux-regular-rebase/result.json)

Core 回归覆盖上游改指、外部 Git 锁、普通 linked worktree 与私有浅历史变更。仅由公用 Git 目录记录浅历史的 linked worktree 仍需验证 libgit2 的计算行为。GPUI 菜单在当前宽度会截断 rebase 文案，界面精确对照和 macOS、Windows 桌面验收待完成。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、491 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百五十步 · Merge 预检与 Tauri 基准

原版从本地非当前分支菜单打开 Merge 对话框，显示来源、目标、默认自动快进选项和冲突预检。Linux 分别回放自动快进、强制生成 merge commit、分叉合并、进入冲突解决、未提交改动、已经是最新和 Esc 取消。快进与强制生成 merge commit 的结果树一致。冲突场景保留原 HEAD，写入正确的 MERGE_HEAD 和三层 index，随后显示冲突横幅。[默认选项](linux-branch-merge-baseline/tauri-preview.png) · [强制 merge commit 选项](linux-branch-merge-baseline/tauri-no-fast-forward.png) · [冲突横幅](linux-branch-merge-baseline/tauri-conflict.png) · [回放数据](linux-branch-merge-baseline/result.json)

共享 Core 以指定仓库、当前 HEAD 和所选分支创建预检，复用原版合并算法。libgit2 可能写入尚未被引用的自动合并 blob。测试在另一仓库活跃时成功读取指定仓库的冲突路径，并核对 HEAD、index、reflog 和工作树。合并目标移到其他提交，或 HEAD 切到同一提交上的其他分支时，原预检会过期。确认执行时需要重新计算，以纳入其间发生的合并属性变化。下一步接入确认、写入和冲突解决面板。[预检入口](../../../src-tauri/core/src/application/branch_checkout/merge.rs)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、492 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百五十一步 · 写入无冲突的 Merge

Core 按预检中的两个分支重新计算合并。自动快进更新到来源分支的提交，强制生成 merge commit 使用来源分支的文件树，分叉合并保留双方父提交并记录合并前的 `ORIG_HEAD`。确认时若快进条件或冲突路径已变化，需重新预检。已包含来源提交时沿用原版的无写入结果，有未提交改动或其他操作持有浅历史锁时也可返回。[执行入口](../../../src-tauri/core/src/application/branch_checkout/merge.rs)

Linux 定向测试覆盖两种快进选项、分叉合并、冲突结果和脏工作树。阻塞 `ORIG_HEAD.lock` 会保留原工作树和 index。reflog 写入故障注入验证了当时写入的 `ORIG_HEAD` 可以还原，同时核对 HEAD、两份 reflog、index、文件字节和 `0700` 权限。Git 认为干净但本地字节经过过滤的 CRLF 文件在目标路径上会触发保护，保留原始文件。[故障回归](../../../src-tauri/core/src/application/use_cases.rs)

冲突结果当前由 Core 返回，建立合并状态和接入 GPUI 面板仍在推进。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、493 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百五十二步 · 写入 Git Merge 冲突状态

Core 在临时工作目录生成冲突文件和含冲突阶段的 index。确认将改变的路径后，只写入已经生成的文件内容，并保留未受影响的工作树字节。发布沿用 Git 的 `MERGE_HEAD`、`MERGE_MODE`、`MERGE_MSG` 和 `ORIG_HEAD`，保持当前分支和 reflog。若完成前仓库选择已变化，按原工作树的目录身份执行回滚。[发布](../../../src-tauri/core/src/application/branch_checkout/commit_rewrite/merge_conflict.rs) · [冲突候选](../../../src-tauri/core/src/application/branch_checkout/merge/conflict.rs)

Linux 定向测试核对合并标记、index 阶段和两侧的 blob，证明 `git merge --abort` 能恢复原工作树。modify/delete 用例保留了未改写的 CRLF 文件，同时核对按属性生成的 CRLF 新文件、index 中的原始 blob 和新 gitlink 的空目录。模拟 checkout 后同一工作区改指其他仓库时，测试核对了原工作树、原 index、`ORIG_HEAD` 和暂存的 Merge 标记回滚。GPUI 菜单和确认对话框随后接入。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、495 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百五十三步 · GPUI 分支侧栏 Merge

本地非当前分支菜单可打开 Merge。对话框展示来源、目标和两个合并选项。预检期间显示 Checking 并允许关闭。脏工作树或已包含来源提交时禁用确认。执行期间显示合并状态，完成后刷新分支、History、工作树和冲突面板。[菜单](linux-branch-merge-gpui/gpui-merge-menu.png) · [确认框](linux-branch-merge-gpui/gpui-preview.png)

Linux 1200 × 920 的七个场景与原版对照通过。自动快进与强制 merge commit 得到相同的结果树。分叉合并核对两条父提交和文件树。冲突核对原 HEAD、MERGE_HEAD、三层 index，并从横幅进入解决面板。未提交改动及已是最新两组点击禁用按钮后仍可用 Esc 退出。取消保持 Git 状态。额外回放让外部 Git 在预检期间改指来源分支，GPUI 拒绝执行并保留改指后的仓库状态。[原版冲突面板](linux-branch-merge-gpui/tauri-conflict-panel.png) · [GPUI 冲突面板](linux-branch-merge-gpui/gpui-conflict-panel.png) · [过期提示](linux-branch-merge-gpui/gpui-stale-target.png) · [双端回放数据](linux-branch-merge-gpui/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、495 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。History 引用标签菜单、遮罩和预检提示的样式精确对齐，以及 macOS、Windows 实机验收仍待完成。

## 第一百五十四步 · History 引用标签的 Checkout、Merge 与复制

右击图谱引用标签会选中对应提交并打开该引用的菜单。本地分支支持 Checkout、Merge 和复制名称，远程分支支持 Checkout 和复制完整名称，标签支持复制。当前分支的 Checkout 和 Merge 禁用，暂停中的 interactive rebase 也会禁用 Merge。Core 对本地和远程 Checkout 检查标签所显示的提交，测试验证准备前或准备后同名引用移动都会拦截写入。[本地分支菜单](linux-history-ref-menus/gpui-graph-local-menu.png) · [Merge 弹窗](linux-history-ref-menus/gpui-graph-merge-dialog.png)

Linux 回放核对了两端的本地分支切换、祖先分支 Merge 预检和三类引用的完整剪贴板内容。通过远程标签 Checkout 的两端均创建了指向同一 OID 的本地 `inspect`，并跟踪 `demo/inspect`。两端均可从 `+N` 列表打开隐藏分支的菜单，提交详情中的标签继续用于展示。GPUI 从 `+N` 打开右键菜单时会先关闭列表，原版保留列表和菜单的嵌套。三个删除入口和菜单几何对齐仍待补齐。[原版展开列表](linux-history-ref-menus/tauri-all-refs-menu.png) · [GPUI 展开列表入口](linux-history-ref-menus/gpui-all-refs-menu.png) · [双端回放数据](linux-history-ref-menus/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、496 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百五十五步 · 从 History 删除标签

图谱标签菜单增加 Delete Tag，打开独立确认框。准备时根据图谱显示的提交选择标签，确认后按记录的 Git 引用删除。并发写入时禁用确认，Git 锁冲突可在同一窗口重试。标签被外部改指后，旧确认会过期并保留新引用。[确认框](linux-history-tag-delete/gpui-delete-dialog.png) · [Git 锁重试](linux-history-tag-delete/gpui-retry-dialog.png) · [过期提示](linux-history-tag-delete/gpui-stale-tag.png)

Linux 两端均通过 Esc 取消和确认删除。回放核对目标引用、原提交、HEAD、index 和工作树，并验证 GPUI 的锁冲突重试和标签改指。Linux `make check`、GPUI 格式检查、构建和 Clippy 通过，共通过 417 项前端测试、496 项 Core 测试和 27 项 GPUI 测试，另有 2 项 Core 测试按项目配置跳过。本地分支与远程分支删除入口待补齐。[原版确认框](linux-history-tag-delete/tauri-delete-dialog.png) · [双端回放数据](linux-history-tag-delete/result.json)

## 第一百五十六步 · 从 History 删除本地分支

图谱本地分支菜单增加 Delete，和标签删除共用确认、写入和重试流程。当前分支的 Delete 禁用。确认时 Core 在 Git 引用锁下核对图谱显示的直接引用及提交。外部移动分支或将同一提交上的直接引用改成符号引用后，旧确认会过期。[GPUI 确认框](linux-history-local-delete/gpui-delete-dialog.png) · [Core 保护](../../../src-tauri/core/src/application/branch_delete.rs)

Linux 双端通过当前分支保护、取消和确认删除。删除后图谱及侧栏刷新，原提交、HEAD、index 和工作树保持原状态。Core 定向测试核对了旧 reflog 清理。GPUI 回放也验证外部改指后保留新引用，以及共用弹窗调整后的标签删除回归。[原版确认框](linux-history-local-delete/tauri-delete-dialog.png) · [GPUI 侧栏刷新](linux-history-local-delete/gpui-sidebar.png) · [双端回放数据](linux-history-local-delete/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、497 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。远程分支删除待接入。

## 第一百五十七步 · History 的本地文件远程分支删除

Linux 原版从图谱选择远程分支时显示 Delete Remote Branch。取消保留两端引用。确认后删除临时裸仓库的分支和本地跟踪引用，保留原提交以及本地 HEAD、index 和工作树。[原版确认框](linux-history-remote-delete-baseline/tauri-confirmation.png) · [回放数据](linux-history-remote-delete-baseline/result.json)

Core 新入口无需同名本地分支，根据图谱显示的跟踪引用和 OID、Git 配置的远程归属和有效 push URL 创建计划。文件传输核对裸仓库身份，在写入目标引用期间持有源端配置和跟踪引用的 Git 锁。定向测试覆盖斜杠远程名称和分支名称、独立 fetch 和 push 目录、源端和远端改指、锁争用、push URL 改指和回指到当前仓库的远程。成功时移除选中 push 目录的引用和对应跟踪引用，保留独立本地分支。网络传输与 GPUI 菜单接入仍在推进。[Core 计划](../../../src-tauri/core/src/application/branch_delete/remote.rs)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、498 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百五十八步 · History 通过 Git 协议删除远程分支

Core 为 `git://` 与 SSH push 地址绑定仓库、图谱跟踪引用和有效 push URL。执行时只允许发送一个指向所选分支及旧 OID 的删除指令，收到完整成功回执后才尝试清理本地跟踪引用。若有关联工作树通过符号分支依赖该跟踪引用，则保留引用。测试使用本机 `git daemon` 验证服务端拒绝、确认后的改指、服务端处理期间的改指、取消和成功。独立的协议夹具验证仅收到逐引用 `ok`、但回执未结束时保留本地跟踪引用。[执行入口](../../../src-tauri/core/src/application/branch_delete/remote/network.rs) · [不完整回执用例](../../../src-tauri/core/src/application/use_cases/tests/history_remote_transport.rs)

本机 HTTP 夹具发现当前 libgit2 在禁止远程重定向的选项下仍会跟随同主机的路径跳转。HTTP(S) 待接入能严格绑定仓库路径的传输。Git 协议按远端公布的分支名和旧 OID 发出删除。标准服务端可能将未公布的符号分支按别名处理，其行为由服务端决定。SSH 实机和 GPUI 菜单回放待执行。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、500 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百五十九步 · History 的 HTTP(S) 远程分支删除

Core 为 HTTP(S) push 地址使用固定仓库路径，从同一端点读取分支公布的 OID 并提交删除。仓库发现与删除请求均禁用跳转和自动重发，能改变原始仓库路径的 URL 改写在发出请求前拦截。收到有效的完整 Git 回执后沿用工作树保护清理跟踪引用。HTTP 传输接入 Git 路径级代理配置及原生凭据提供方，Basic 认证可使用系统凭据或输入的用户名和令牌。[执行入口](../../../src-tauri/core/src/infrastructure/git/remote/http_delete.rs) · [凭据提供方](../../../src-tauri/core/src/infrastructure/git/credentials.rs)

Linux 本机使用标准 `git http-backend` 回放七种情况。可规范化到其他路径的 URL 不产生请求。发现阶段和写入阶段的同主机跳转均被拦截。错误凭据返回绑定原地址的认证请求。远程引用变化时只有仓库发现请求。错误包长度不会被识别为完整回执。成功场景同时验证路径级代理覆盖、实际远端引用删除及本地跟踪引用清理。只在处理写请求时挑战认证的服务端会返回认证提示，应用重试仍需沿用原确认计划。外部 HTTPS、公司认证方式及图谱入口的桌面回放待验。[自动化回放](../../../src-tauri/core/src/application/use_cases/tests/history_remote_transport.rs)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、501 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十步 · 从 GPUI History 删除远程分支

图谱的远程分支标签菜单增加 Delete Remote Branch。确认框绑定选中仓库、远程和图谱显示的提交。文件、Git 和 HTTP(S) 远程共用确认入口。认证挑战从确认框打开用户名和令牌提示，取消认证可回到原确认框，提交凭据只重试原计划。操作在收到实际结果前保持忙碌，避免等待超时后重复提交。[图谱菜单](linux-history-remote-delete-gpui/gpui-menu.png) · [确认框](linux-history-remote-delete-gpui/gpui-confirmation.png) · [认证提示](linux-history-remote-delete-gpui/gpui-auth.png)

Linux 1200 × 920 的文件远程取消及确认结果与原版一致。成功后图谱和侧栏刷新，远端提交、原本地 HEAD、index 和工作区状态均保留。远程分支在确认后改指时，测试核对了新远端引用及原跟踪引用。回环 HTTP 服务验证了取消认证保留引用，重新确认并提交凭据后只收到一次授权的删除请求。[侧栏刷新](linux-history-remote-delete-gpui/gpui-sidebar.png) · [过期提示](linux-history-remote-delete-gpui/gpui-stale.png) · [认证取消](linux-history-remote-delete-gpui/gpui-auth-cancel.png) · [认证重试](linux-history-remote-delete-gpui/gpui-auth-retry.png) · [双端回放数据](linux-history-remote-delete-gpui/result.json)

菜单文字宽度和弹窗布局留在界面对齐阶段逐项对照。SSH、外部 HTTPS 及 macOS 和 Windows 新增流程的桌面验收待执行。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、501 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十一步 · 从侧栏推送选中的本地分支

侧栏从当前仓库读取远程列表。无远程时 Push 禁用；只有一个远程时，菜单显示远程名称，确认框展示所选本地分支和目标。确认提交普通分支 Push，沿用认证和进度状态。核心在确认时保存所选源分支的 OID、仓库身份和有效 push URL。认证重试继续使用该计划。[原版菜单](linux-sidebar-branch-push/tauri-single-menu.png) · [GPUI 确认框](linux-sidebar-branch-push/gpui-confirmation.png)

Linux 双端回放核对无远程状态、取消以及推送非当前分支。远端获得所选分支，当前分支、index、工作树和标签保持原状态。GPUI 回放还覆盖确认后修改 push URL。Core 针对文件远程验证独立 fetch 与 push 地址、相对路径、目标换址、源分支改指和 detached HEAD。文件传输使用同一规范路径完成协商和写入，并按配置映射更新原跟踪引用。普通网络 Push 仍沿用共享 Git 传输的服务端跳转规则。[目标变化提示](linux-sidebar-branch-push/gpui-destination-changed.png) · [回放数据](linux-sidebar-branch-push/result.json) · [目标绑定](../../../src-tauri/core/src/infrastructure/git/remote/push_target.rs)

原版的多远程子菜单已经回放，GPUI 对应选择仍待接入。菜单宽度、确认框样式和新流程的 macOS、Windows 实机验收留待界面对齐阶段。[原版多远程子菜单](linux-sidebar-branch-push/tauri-remote-options.png)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、502 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十二步 · 侧栏 Push 的多远程选择

配置多个远程时，侧栏 Push 展开目标子菜单。鼠标悬停或键盘进入后选择目标，沿用上一阶段绑定分支和目的地的确认。Esc 与左方向键返回主菜单。鼠标移到其他菜单项时，焦点回到可见的主菜单。长列表支持滚动和 Home、End 导航。[GPUI 远程选择](linux-sidebar-branch-push-multiple/gpui-remote-options.png) · [确认目标](linux-sidebar-branch-push-multiple/gpui-target-confirmation.png)

Linux 1200 × 920 回放中，原版和 GPUI 都只向选中的远程推送该分支，取消保持各远程引用。GPUI 回放覆盖键盘选项、Esc 返回主菜单、鼠标关闭子菜单后重新用键盘打开，以及配置 12 个远程时用 End 滚动并选择最后一项。无远程与单远程回归均通过。当前分支、index、工作树、标签与预览库保持原状态。[原版子菜单](linux-sidebar-branch-push/tauri-remote-options.png) · [返回主菜单](linux-sidebar-branch-push-multiple/gpui-return-to-parent.png) · [键盘回放](linux-sidebar-branch-push-multiple/gpui-keyboard-after-hover.png) · [长列表](linux-sidebar-branch-push-multiple/gpui-last-remote.png) · [回放数据](linux-sidebar-branch-push-multiple/result.json)

主菜单与子菜单的尺寸、位置和字体留待界面对齐阶段，macOS 与 Windows 的新增流程待实机验收。Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、502 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十三步 · 侧栏删除前绑定多个远程对应分支

Core 在本地删除前按跟踪引用归属准备文件、Git、SSH 和 HTTP(S) 对应分支，各自保留当时的 OID 和实际 push 地址。归属有重叠、配置映射到其他分支、或 URL 会被改写到不同仓库路径时，无法提供完整计划。定向测试结合文件与网络远程，覆盖斜杠远程名、独立 OID、归属变更及无效 URL。先删除本地分支后，测试验证文件对应分支仍可删除，过期的网络计划保持跟踪引用，未选中的分支保留。[Core 计划](../../../src-tauri/core/src/application/branch_delete/remote.rs) · [回归用例](../../../src-tauri/core/src/application/use_cases.rs)

原版 Linux 桌面回放勾选同时删除远程分支。本地引用在服务器发出认证提示前已删除。取消认证保留远程及跟踪引用，输入凭据成功时一并删除。另用本地文件 fetch 与独立 HTTP push 地址回放，原版重试仍未向 push 服务提供凭据。新 Core 绑定实际 push 地址，侧栏认证调度随后接入。[原版确认框](linux-sidebar-network-delete-baseline/tauri-confirmation.png) · [原版认证](linux-sidebar-network-delete-baseline/tauri-authentication.png) · [原版分离地址错误](linux-sidebar-network-delete-baseline/tauri-distinct-push-auth-error.png) · [回放数据](linux-sidebar-network-delete-baseline/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、503 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十四步 · 从侧栏同时删除本地和网络远程分支

侧栏勾选项使用确认前准备的对应分支序列。本地分支只删除一次。文件与网络远程按序执行，认证提示仅对当前远程打开，输入凭据后继续同一确认计划。认证取消或错误保留已完成的本地删除，并在状态栏说明部分完成。关闭忙碌的确认框会发出远程取消信号，已发送的操作仍等待实际结果。[GPUI 确认框](linux-sidebar-network-delete-gpui/gpui-confirmation.png) · [GPUI 认证](linux-sidebar-network-delete-gpui/gpui-authentication.png) · [远程调度](../../../src-gpui/src/branch_metadata/remote_batch.rs)

Linux 1200 × 920 的取消认证与成功删除结果和原版一致。额外回放覆盖混合文件和 HTTP 对应分支、单独文件远程、不同 fetch 和 push 地址、错误凭据及认证期间远端改指。混合回放在认证前确认文件分支已删除，重试时服务器只收到一次授权删除请求。延迟 HTTP 仓库发现时分别用 Cancel 和 Esc 关闭确认，随后放行服务器，两组均只有发现请求，远端分支及跟踪引用均保留。预览数据库、HEAD、index 和工作树保持原状态。[成功结果](linux-sidebar-network-delete-gpui/gpui-deleted.png) · [认证取消](linux-sidebar-network-delete-gpui/gpui-auth-cancelled.png) · [过期提示](linux-sidebar-network-delete-gpui/gpui-stale-result.png) · [执行中取消](linux-sidebar-network-delete-gpui/gpui-cancelled-in-flight.png) · [回放数据](linux-sidebar-network-delete-gpui/result.json)

勾选项、遮罩与提示的样式及 macOS、Windows 实机对照留在验收阶段。外部 SSH 认证方式和系统凭据回退提示仍待跨平台验证。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、503 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十五步 · 共享终端及编辑器检测与启动

终端和编辑器的平台目录、安装检测、命令构造与启动确认移入共享 Core。原 Tauri 命令继续提供相同的 ID、名称、参数和错误结果。Linux 的原版与使用新 Core 重建的 Tauri 均识别夹具终端和编辑器。Esc 关闭选择菜单时无启动记录。选择 GNOME Terminal 和 Visual Studio Code 后，直接点击记住的工具可打开切换后的仓库。带空格的仓库目录保持单一参数，两端记录的工具、cwd 和 argv 均一致。[终端选择](linux-external-tools-baseline/tauri-terminal-choices.png) · [编辑器选择](linux-external-tools-baseline/tauri-editor-choices.png) · [共享 Core 的 Tauri 回放](linux-external-tools-baseline/tauri-shared-launchers.png) · [进程回放数据](linux-external-tools-baseline/result.json)

Linux 的六项工具定向测试在 Core 中通过，覆盖安装顺序、终端别名、单参数路径、实际启动和即时失败。macOS 应用包及 Windows 安装目录的代码沿用原入口，实机验收待执行。GPUI 工具栏入口、原生偏好和文件管理器随后接入。[共享工具代码](../../../src-tauri/core/src/infrastructure/external_tools/mod.rs)

Linux `make check`、Tauri 前端打包及 custom-protocol 构建、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、509 项 Core 测试和 27 项 GPUI 测试通过，Core 的计数包含本步迁入的 6 项工具测试，另有 2 项按项目配置跳过。

## 第一百六十六步 · GPUI 工具栏打开文件管理器

工作区选择右侧的 Files 入口使用原版中英文文案和辅助功能名称。无可用仓库时禁用。点击将仓库固定在该次操作，后台解析工作树目录，交由默认文件管理器打开。失效目录会返回错误，由当前仓库的状态栏显示。[工具栏入口](../../../src-gpui/src/main.rs) · [原生启动器](../../../src-tauri/core/src/infrastructure/external_tools/mod.rs)

Linux 1200 × 920 桌面回放中，原版和 GPUI 在空工作台均未发起调用。选中 Atlas 后打开该目录，再切换到 Beacon 后打开新目录。夹具记录两次 `xdg-open` 均以单一参数收到带空格的完整路径。两次回放的预览数据库保持原状态。[原版空工作台](linux-file-manager/tauri-empty-files.png) · [GPUI 空工作台](linux-file-manager/gpui-empty-files.png) · [GPUI 切库回放](linux-file-manager/gpui-beacon-opened.png) · [回放数据](linux-file-manager/result.json)

代码审查后，目录检查与启动共用同一个绝对路径，Windows 启用原版使用的 ShellExecute 路径。无目录与普通文件拒绝启动的回归用例通过。文件按钮的响应式折叠、错误提示样式及 macOS 和 Windows 实机回放留待验收。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十七步 · GPUI 终端与编辑器选择和首选项

原生 Terminal 与 Editor 下拉菜单从共享 Core 检测工具，支持鼠标和键盘选择。首次成功启动后显示首选工具按钮，可直接打开当前仓库，箭头继续提供可选工具与 Current 标记。启动固定到用户触发时的仓库，错误仅在该仓库仍活跃时提示。工具偏好通过独立 SQLite 写入，可跨进程重启恢复。[菜单和启动](../../../src-gpui/src/external_tool_picker.rs) · [偏好保存](../../../src-gpui/src/preferences.rs)

Linux 1200 × 920 回放中，Esc 关闭后焦点回到触发按钮，Enter 重新打开，方向键和 Enter 启动 GNOME Terminal。切库会关闭旧菜单，直接启动首选工具使用新仓库的路径。移除已选编辑器后显示错误，移除全部支持的编辑器后菜单显示空状态。恢复安装后重新检测并恢复首选，重启后两个首选均可直接启动。进程记录含六次预期启动，cwd 与参数和对应仓库一致，预览目录的 SQLite catalog 保持原状态。[终端键盘回放](linux-external-tools-gpui/gpui-terminal-keyboard-reopened.png) · [编辑器 Current](linux-external-tools-gpui/gpui-current-editor-reappears.png) · [重启恢复](linux-external-tools-gpui/gpui-restart-preferences.png) · [回放数据](linux-external-tools-gpui/result.json)

复核验证忙碌时禁用触发键，菜单状态按仓库切换。控件尺寸、贴边位置与样式纳入后续界面对齐。旧版 WebView 的首选项导入及 macOS、Windows 原生工具回放留在迁移和实机验收阶段。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十八步 · 命令面板本地动作和提交定位

原生窗口使用默认 Ctrl+K 或 Cmd+K 切换命令面板。首次打开时输入框获取焦点，方向键选择，Enter 执行当前行，Esc 或点击遮罩关闭。提交搜索复用 History 工具栏的分页查询，并在仓库切换后清理旧查询、页游标与选中项。同一查询内保留命令 ID 或提交 SHA。Fetch、Pull、Push 复用工作台既有的确认及同步入口。[命令面板](../../../src-gpui/src/command_palette.rs) · [分页搜索](../../../src-gpui/src/search.rs)

Linux 1200 × 920 回放在原版和 GPUI 验证快捷键、Esc、切库搜索，以及从 Beacon 切到 Atlas 后定位第 300 条之外的提交。GPUI 额外验证 Tab 到继续搜索再按 Enter 载入后续页，原有 History 搜索可独立定位同一提交。Fetch 从临时本地远程取回 marker 引用，Pull 和 Push 打开已有确认框并可取消。预览数据库保持原状态。[原版结果](linux-command-palette/tauri-atlas-result.png) · [GPUI 定位](linux-command-palette/gpui-atlas-located.png) · [继续分页](linux-command-palette/gpui-keyboard-continue-search.png) · [回放数据](linux-command-palette/result.json)

设置入口、替代快捷键和 AI 动作及脱敏预览继续补齐。布局、动效、中文输入法和 macOS、Windows 快捷键实机对照在后续验收。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 27 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百六十九步 · 独立可写的 GPUI 预览档案

`gitwave-gpui --preview-profile` 从平台本地数据目录下的 `GitWave-GPUI-Preview/state.db` 启动。工作区和应用设置共用原有 SQLite schema、WAL、迁移及写入设置。带数据库路径的入口继续使用只读工作区和内存应用设置。独立档案为应用菜单及工作区管理提供持久化后端。[预览档案入口](../../../src-gpui/src/main.rs) · [隔离校验](../../../src-gpui/src/data.rs) · [共享 SQLite 初始化](../../../src-tauri/core/src/infrastructure/persistence/sqlite.rs)

目录创建前后校验实际路径，防止稳定版目录与预览目录指到同一位置。预览工作区库与偏好库都核对主文件和 SQLite sidecar，覆盖稳定版及传入数据库的词法和实际路径。Unix 用文件元数据比较身份，避免对活动 SQLite 文件的锁产生影响。发现偏好路径冲突时，装载独立档案并在内存中保留当次偏好。

Linux 1200 × 920 回放验证首次启动创建独立空档案，夹具写入的工作区和应用设置跨进程保留，位置参数继续展示原数据副本。另将预览偏好文件硬链接到稳定数据库，应用检测冲突后仍能显示独立工作区。各轮验证在临时目录内执行，稳定数据库和输入副本的校验值一致。macOS、Windows 的实际应用数据路径和旧数据导入留待实机迁移验收。[首次启动](linux-private-preview-profile/gpui-profile-empty-workspaces.png) · [重启恢复](linux-private-preview-profile/gpui-profile-reopened-workspaces.png) · [偏好别名回放](linux-private-preview-profile/gpui-layout-alias-workspaces.png) · [回放数据](linux-private-preview-profile/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 32 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百七十步 · Workspace 菜单中新建工作区

GPUI 的独立预览档案通过 Workspace 菜单打开新建表单，使用原版中英文标签、空输入禁用及 Enter 提交。提交走共享 Core，成功后选中新工作区并写入预览选择。工作区选择器按显示顺序映射到稳定会话索引，保留已打开的其他会话。macOS 代码保留既有原生菜单，并单独加入 Workspace。只读副本继续使用工作区选择器。[新建表单和菜单](../../../src-gpui/src/workspace_edit.rs) · [选择器](../../../src-gpui/src/workspace_menu.rs)

Linux 原版和 GPUI 均通过空输入、取消、带空格名称、Enter 与按钮创建、自动选择和重启恢复。GPUI 额外验证 SQLite 写锁延迟提交期间，Cancel、Esc 和遮罩点击均保持表单，放行后保存一次并选中新工作区。键盘按名称切换两个新工作区和空工作台命令面板的回归通过。稳定库与只读数据副本的校验值保持一致。[原版新建](linux-workspace-create/tauri-new-form-2.png) · [GPUI 提交等待](linux-workspace-create/gpui-commit-in-flight-keeps-form.png) · [工作区列表](linux-workspace-create/gpui-two-workspaces.png) · [回放数据](linux-workspace-create/result.json)

菜单的其他操作、准确的界面对齐、macOS 和 Windows 菜单实机验收随后推进。

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 32 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百七十一步 · 重命名当前工作区

独立预览档案的 Workspace 菜单包含 Rename，选中工作区后可用。表单预填名称，支持 Esc 取消和 Enter 保存，按打开时的工作区 ID 提交。Core 在同一次更新返回 ID、名称和时间戳。工作台更新名称和选择器排序，保留仓库引用、当前仓库及会话。原版 Tauri 的 IPC 返回类型保持一致。[工作区表单和菜单](../../../src-gpui/src/workspace_edit.rs) · [共享用例](../../../src-tauri/core/src/application/use_cases.rs)

Linux 原版与 GPUI 均验证未选工作区时禁用 Rename、预填、取消、输入两侧空格并保存，以及切换工作区后按新名称返回。重启恢复工作区和 Atlas，SQLite 工作区 ID 与仓库引用保持一致，Atlas 的 HEAD、index 和工作树状态相同。GPUI 独立档案的操作保持稳定版数据库原校验值。共享表单回归覆盖 New 的创建、提交等待和重启恢复。[原版表单](linux-workspace-rename/tauri-confirmed-form.png) · [GPUI 保存后](linux-workspace-rename/gpui-workspace-renamed.png) · [GPUI 重启](linux-workspace-rename/gpui-restart-restored.png) · [回放数据](linux-workspace-rename/result.json)

macOS 按活动工作区更新菜单可用性，实际平台验收待执行。Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 32 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百七十二步 · 删除工作区并保留仓库

Workspace 的 Delete 为活动工作区打开原版确认说明。确认按打开时的 ID 调用共享 Core，移除工作区及其仓库记录。成功后清空活动选择并保留其余工作区的会话和上次仓库。独立偏好表持久化空选择，已有预览偏好迁移后继续恢复原工作区。[确认框](../../../src-gpui/src/catalog_remove.rs) · [偏好](../../../src-gpui/src/preferences.rs)

Linux 原版与 GPUI 的回放覆盖未选工作区、Esc 取消、确认、重启后的空选择，以及切回其他工作区时恢复 Aurora。SQLite 中仅移除了目标工作区和它的仓库引用。四个夹具仓库的文件校验值、HEAD、index、配置和工作树状态保持一致，GPUI 的稳定版数据库校验值也保持一致。[原版确认](linux-workspace-delete/tauri-confirm-form.png) · [GPUI 确认](linux-workspace-delete/gpui-confirm-form.png) · [重启后的选择](linux-workspace-delete/gpui-restart-no-selection.png) · [回放数据](linux-workspace-delete/result.json)

额外用延迟响应的环回 HTTP 夹具在 Fetch 期间完成工作区删除，原仓库视图保持到同步正常收尾。服务返回失败后，操作历史记录结果并释放全局同步状态。macOS 和 Windows 的菜单、焦点和实际配置目录验收仍待执行。[同步收尾](linux-workspace-delete/gpui-fetch-finished-after-delete.png)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 33 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百七十三步 · 导出工作区传输文件

活动工作区的 Export 打开原版文案、工作区名称预填、路径输入和键盘提交。共享 Core 序列化 `version`、`name` 和按顺序排列的仓库路径。GPUI 将文件写入同目录临时文件，复核输入解析后原子发布。默认名称转成单个可移植文件名。现有稳定库、预览目录库、偏好库、SQLite sidecar 和文件别名受保护，目标须是普通文件或尚未创建的文件。[导出表单](../../../src-gpui/src/workspace_transfer.rs) · [共享格式](../../../src-tauri/core/src/application/use_cases.rs) · [目标检查](../../../src-gpui/src/data.rs)

Linux 原版和 GPUI 均通过空工作区禁用、默认名称、取消、输出目录不存在时的错误与重试。覆盖的带空格路径内原有文件后，归一化 JSON 内容与顺序一致，夹具 AI 模型和提示词留在目录库。GPUI 额外拒绝活动数据库、尚未生成的不同大小写 WAL 文件名、稳定库硬链接和 FIFO，并能继续键盘更正路径。两端目录库和 GPUI 稳定版数据库校验值保持一致。[原版预填](linux-workspace-export/tauri-default-filename.png) · [GPUI 结果](linux-workspace-export/gpui-exported.png) · [稳定库硬链接](linux-workspace-export/gpui-stable-database-alias-protected.png) · [回放数据](linux-workspace-export/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、510 项 Core 测试和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。导入、macOS 和 Windows 的文件发布实机回放随后完成。

## 第一百七十四步 · 导入工作区传输文件

独立预览档案的 Workspace 菜单可直接打开 Import。输入路径后由共享 Core 读取 v1 文件，创建工作区并按文件顺序添加现存的 Git 仓库。跳过缺失路径，直接返回已写入的仓库记录。原版 Tauri 的 Summary 字段保持一致。GPUI 复用工作区选择流程，激活导入的工作区和首个可用仓库。[传输表单](../../../src-gpui/src/workspace_transfer.rs) · [导入用例](../../../src-tauri/core/src/application/use_cases.rs)

Linux 原版与 GPUI 均验证空输入、取消、无效文件提示、重试、仓库顺序与初始选择。GPUI 同时回放 FIFO 和超过 64 MiB 的稀疏文件，两个错误均可从原输入继续更正。导入路径只读普通文件，Core 对打开的文件限制实际读取量，避免过大文件占用内存。源 JSON 和 GPUI 稳定版目录库校验值保持一致。共享表单的导出回归也通过。[GPUI 导入结果](linux-workspace-import/gpui-first-valid-repository-selected.png) · [超限提示](linux-workspace-import/gpui-oversized-file-rejected.png) · [回放数据](linux-workspace-import/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、512 项 Core 测试和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。macOS、Windows 实机验收仍待执行。

## 第一百七十五步 · 添加现有 Git 仓库

独立预览档案的 Repository 菜单可为活动工作区注册本地仓库。手输路径可按 Enter 放入待选列表，确认时也会收录仍在输入框里的路径。目录选择器支持多选并保留系统返回的原始路径。共享 Core 按输入顺序处理路径、跳过重复项并报告失败。全部未添加时保留表单，部分成功时显示计数，选中最后成功的仓库，并在标签溢出时滚动到它。[添加表单](../../../src-gpui/src/repository_add.rs) · [共享用例](../../../src-tauri/core/src/application/use_cases.rs) · [标签定位](../../../src-gpui/src/repo_tabs.rs)

Linux 原版与 GPUI 回放覆盖未选工作区、空输入、取消、无效路径与重复仓库、Enter 暂存、批量添加顺序，以及最后成功仓库的选中和重启恢复。新仓库和既有仓库的 Git HEAD、GPUI 稳定版目录库校验值保持一致。GPUI 通过 Linux 文件选择器的 D-Bus 测试替身验证多目录请求、含尾随空格的路径和标签溢出。系统文件选择器及 macOS、Windows 的实机验收待执行。[回放数据](linux-repository-add/result.json) · [标签溢出](linux-repository-add/gpui-overflow-active-tab.png)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、512 项 Core 测试和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。弹窗字体、表单间距和遮罩效果待界面对齐阶段处理。[原版表单](linux-repository-add/tauri-empty-form.png) · [GPUI 表单](linux-repository-add/gpui-empty-form.png)

## 第一百七十六步 · 初始化仓库

活动工作区的 Repository 菜单可打开 Init。表单支持手输目标目录或者通过系统选择单个目录，按 Enter 或点击 Create 后在后台调用原版共享用例。完成后按打开时的工作区 ID 加入目录库，激活新仓库并保存选中项。选择器路径保留原始字符，单行输入框对制表符和换行使用转义显示。手动修改后，提交按修改后的文本解析。[初始化入口](../../../src-gpui/src/repository_add.rs) · [共享用例](../../../src-tauri/core/src/application/use_cases.rs)

Linux 原版和 GPUI 在未选工作区、空输入、取消、目标是普通文件、键盘重试、创建新目录和初始化已有文件的目录等场景对照通过。新仓库的 HEAD 指向尚无提交的 main。已有目录文件、原目录库条目及 GPUI 所在设备的稳定版目录库校验值保持一致。两端均持久化最后初始化的仓库选择。GPUI 用 D-Bus 测试替身验证单目录选择及带制表符路径，系统文件选择器的实机测试待执行。[原版结果](linux-repository-init/tauri-button-initialized.png) · [GPUI 结果](linux-repository-init/gpui-button-initialized.png) · [回放数据](linux-repository-init/result.json)

共享 Core 延续对已有 Git 工作树的处理。libgit2 可以重初始化，成功后目录库会写入新的仓库记录。本阶段回放的新建目标与含普通文件的目录原先均为非 Git 目录。GPUI 的 Add 批量路径回归通过。Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、512 项 Core 测试和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百七十七步 · Clone 基本流程与取消

活动工作区的 Repository 菜单可打开 Clone，输入来源和目标目录，支持 Enter、Clone 按钮和目录选择。传输对象、增量和字节计数从共享 Git 回调进入进度区。完成后按固定工作区 ID 写入仓库记录并选中新仓库。认证提示和非空目录的覆盖确认随后实施。[Clone 表单](../../../src-gpui/src/repository_clone.rs)

GPUI 将传输放在专用临时目录，Unix 上以 0700 创建该目录。新目标通过不覆盖重命名发布。已有空目录保留原目录身份及访问控制，使用持有的目录句柄逐项发布，最后写入 .git 标记。并发冲突时，目录里其他程序的文件和已发布的检出文件均保留。提前取消和超时释放表单与同步占用，旧传输收尾时仅更新该次实际结果，保留之后的仓库选择。[共享克隆发布](../../../src-tauri/core/src/infrastructure/git/repo_adapter/clone_destination.rs)

Linux 原版与 GPUI 均通过工作区门槛、取消、非空目录保护、更改目标后重试、全新目录与已有空目录的克隆对照。仓库 HEAD 和检出文件与来源一致，活动仓库记录成功写入。GPUI 的环回 Git 夹具保持连接空闲，取消后下一次克隆先于旧连接完成。目标中并发写入的文件保留，释放连接后临时目录清理完成。慢速环回传输显示了对象、增量和字节计数，克隆后的提交和二进制文件与来源相同。超时沿用同一请求归属，180 秒的实机计时、系统选择器与三端系统验证待执行。[回放数据](linux-repository-clone/result.json) · [取消后恢复](linux-repository-clone/gpui-cancel-releases-foreground.png) · [传输计数](linux-repository-clone/gpui-observed-transfer-counts.png)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、516 项 Core 测试和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百七十八步 · 隔离 Clone 的凭证存储反馈

每次 GPUI Clone 创建自己的凭证存储结果，随当前请求的仓库结果一起返回。系统凭证助手和应用内凭证提供器共用这个请求内的结果。前一次请求在取消或超时后仍可能收尾，结果继续留在它自己的请求里。现有 Tauri 命令及其他同步入口保留原事件路径。[GPUI 结果处理](../../../src-gpui/src/repository_clone.rs) · [共享存储结果](../../../src-tauri/core/src/infrastructure/git/credentials.rs)

Linux 环回 HTTP 仓库使用独立的凭证助手夹具完成认证和克隆。凭证助手返回存储错误，测试 keyring 不可用，GPUI 在成功检出并激活仓库后显示对应提示。提交、检出文件、目录库和稳定版档案校验通过。Core 增加交错读取两次凭证存储结果的回归测试。[Linux 回放](linux-clone-credential-storage/result.json) · [成功克隆与存储提示](linux-clone-credential-storage/gpui-clone-saved-with-credential-warning.png)

认证弹窗和重试仍待接入。评审确认重定向后 libgit2 的凭证回调可能仍接收原始 URL，待传输层校验实际服务器来源，并绑定重试前后的目标目录身份。Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端测试、517 项 Core 测试和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百七十九步 · 固定 Clone 的 HTTP 来源

GPUI Clone 选择 libgit2 的同来源限制。传输层在初次连接前检查 `insteadOf` 改写的实际 URL，在 HTTP 和 WinHTTP 重放前检查重定向目标。协议、主机和有效端口必须一致，同来源的路径变更继续支持。来源拒绝会返回网络错误，保留凭证助手中已有的记录。现有 Tauri Clone 使用原有重定向策略。[共享入口](../../../src-tauri/core/src/infrastructure/git/repo_adapter.rs) · [依赖补丁和来源](../../../src-tauri/vendor/README.md)

固定版本的 libgit2 源包按注册表校验值存入独立提交 `d87282d`。两个 Cargo 工作区使用这份源码，Core 编译时要求补丁标记。Linux 构建验证强制链接系统 libgit2 的请求会失败。预览 CI 的三端矩阵运行 `clone_origin`，依赖源码和锁文件变更均触发此矩阵。[CI 配置](../../../.github/workflows/gpui-preview.yml)

Linux Core 的四个环回测试覆盖跨端口重定向、同来源重定向、跨端口 `insteadOf` 和同来源 `insteadOf`。GPUI 桌面回放确认两条跨来源路径的替代服务器均收到零请求，失败保留目标目录与目录库。同来源重定向后，Git HEAD 与检出内容匹配并激活新仓库。[回放数据](linux-clone-origin/result.json) · [拒绝重定向](linux-clone-origin/gpui-cross-origin-redirect-rejected.png) · [拒绝 URL 改写](linux-clone-origin/gpui-cross-origin-url-rule-rejected.png) · [同来源成功](linux-clone-origin/gpui-same-origin-clone-complete.png)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端、521 项 Core 和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。macOS 与 Windows 运行结果由预览 CI 验证。认证重试还需复用初次提交绑定的目标目录身份，再接入应用内凭证弹窗。

## 第一百八十步 · 保存 Clone 的目标目录身份

GPUI 在首次提交后于后台捕获目标及父目录的身份，用这份计划执行 Clone。后续传输复用计划，重新检查目标和父目录。原来为空的目标被替换、原来缺失的目标被创建，或父目录发生变化时，当前请求会提示目标变更并保留已有文件。[GPUI 提交](../../../src-gpui/src/repository_clone.rs) · [目录身份检查](../../../src-tauri/core/src/infrastructure/git/repo_adapter/clone_destination.rs)

传输前再次核对临时目录身份。libgit2 传输仍通过路径执行，发布使用已打开的临时目录与目标目录。Unix 通过目录描述符逐项发布并清理临时目录，Windows 在发布期间持有禁止删除共享的句柄。测试模拟校验后替换临时目录，确认原检出内容进入目标，替换目录的文件保留，原临时目录清理完成。[Core 回归](../../../src-tauri/core/src/infrastructure/git/repo_adapter/clone_destination.rs)

Linux Core 的 13 项 Clone 相关检查通过。GPUI 回放通过全新目录、已有空目录、非空保护、取消后立即重试及临时目录清理。Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端、526 项 Core 和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。[回放数据](linux-clone-destination-plan/result.json) · [已有空目录](linux-clone-destination-plan/gpui-empty-destination.png) · [取消后恢复](linux-clone-destination-plan/gpui-new-clone-while-prior-socket-stalled.png)

三端预览 CI 使用同一筛选包含来源和目标目录测试。下一阶段使用这份目标目录计划接入一次性凭证弹窗和重试。

## 第一百八十一步 · Clone 凭证弹窗与一次重试

GPUI 的 HTTP(S) Clone 在收到认证挑战时显示实际主机和端口，复用 Fetch、Pull 和 Push 的凭证表单。提交凭证后沿用首次提交的来源、工作区和目标目录计划。关闭凭证表单会回到 Clone 表单，认证重试失败时保留原输入并显示错误。认证等待与传输共用同一个操作标识。[Clone 表单与重试](../../../src-gpui/src/repository_clone.rs) · [凭证表单](../../../src-gpui/src/fetch_auth.rs)

共享 Core 在连接前校验 HTTP 地址，要求应用与原生传输对协议、主机和端口的解释一致，并拒绝来源不匹配的重试凭证。带记住选项的凭证在成功传输且实际提供给原生 HTTP 回调后提交给存储。现有应用钥匙串回退按主机与账户索引。评审复核了来源、混合大小写协议的凭证选择和存储条件。[来源校验](../../../src-tauri/core/src/infrastructure/git/repo_adapter.rs) · [凭证提供器](../../../src-tauri/core/src/infrastructure/git/credentials.rs)

Linux 原版和 GPUI 回放通过关闭认证、错误凭证、成功激活仓库以及开启和关闭记住选项。GPUI 另验证等待认证时替换目录会保留替换目录的文件，混合大小写协议仍使用输入凭证，服务器改为匿名后不存储未使用的凭证。回放使用隔离配置、环回 Git HTTP 服务和可丢弃的凭证助手。macOS、Windows 和系统钥匙串的实机对照待执行。[原版凭证弹窗](linux-clone-auth/tauri-cancelled-auth-challenge.png) · [GPUI 凭证弹窗](linux-clone-auth/gpui-cancelled-auth-challenge.png) · [拒绝变更的目标](linux-clone-auth/gpui-changed-destination-rejected.png) · [成功激活](linux-clone-auth/gpui-authenticated-repo-active.png) · [回放数据](linux-clone-auth/result.json)

Linux `make check`、GPUI 构建、格式检查和 Clippy 通过。417 项前端、529 项 Core 和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。Core 结果含 16 项 Clone 来源与目标检查。下一阶段核对非空目标的重试行为。

## 第一百八十二步 · 原版 Clone 非空目标重试基准

Linux 原版在首次提交非空目标时保留表单、来源、目标和已有文件。表单提示目标非空，主按钮切换到 Retry。Esc 关闭表单，目标文件和工作区目录库保持一致。重新提交后点击 Retry，会替换目标目录并把完成的检出加入当前工作区。回放核对了来源 HEAD、检出文件、旧文件移除和活动仓库记录。所有路径位于可丢弃的隔离夹具。[非空提示](linux-clone-nonempty-baseline/tauri-nonempty-warning.png) · [取消](linux-clone-nonempty-baseline/tauri-nonempty-cancelled.png) · [重试结果](linux-clone-nonempty-baseline/tauri-replacement-repo-active.png) · [回放数据](linux-clone-nonempty-baseline/result.json)

原版在开始重试传输前清空目录。GPUI 将用首次提交捕获的目录身份约束重试，并在独立目录完成检出后替换获准的目标。替换前的失败或取消会保留原目录。[原版重试入口](../../../src/components/ActionBar.tsx) · [原版共享用例](../../../src-tauri/core/src/application/use_cases.rs)

## 第一百八十三步 · GPUI Clone 非空目标重试

首次提交非空目录后保留表单，并显示 Retry 及替换说明。确认绑定该按钮渲染时的来源、工作区、目录及其顶层条目。修改来源或目标会清除确认，输入框的 Enter 不触发替换。认证重试仍沿用同一个已确认的请求。[Clone 表单](../../../src-gpui/src/repository_clone.rs)

传输结束后，Core 保留目标根目录及其访问权限，用无覆盖移动发布检出内容。发布前及移动条目前后复核身份，遇到目录被替换、同名条目换成另一个文件或新增顶层条目时退出。部分发布失败时先撤回已经安装的检出条目，再恢复旧条目。已撤回的文件和未能恢复的文件保留在恢复目录，错误提示显示路径。[共享发布流程](../../../src-tauri/core/src/infrastructure/git/repo_adapter/clone_destination.rs)

GPUI 将原文件保存在新仓库 `.git` 下的恢复目录，在完成提示中显示位置。Git 的工作树和暂存操作不会收录该目录。原版的 Retry 会清空目标，此处保留恢复副本。[原版基准](linux-clone-nonempty-baseline/result.json) · [工作区登记与恢复位置](../../../src-tauri/core/src/application/use_cases.rs)

Linux GPUI 回放覆盖非空提示、Enter 重复输入、Esc 取消、Clone 失败后的原文件保留和 Retry 成功。新检出的 HEAD、文件和工作区记录与来源一致，原目录身份和权限保持一致。回放核对了恢复文件内容、提示位置以及 `git status --porcelain` 的干净工作树。Clone 认证回归也通过。[替换提示](linux-clone-nonempty/gpui-nonempty-warning.png) · [传输失败](linux-clone-nonempty/gpui-failed-transfer-retains-original.png) · [完成和恢复路径](linux-clone-nonempty/gpui-replacement-repo-active.png) · [回放数据](linux-clone-nonempty/result.json)

Linux `make check`、GPUI 格式检查、构建和 Clippy 通过。417 项前端、534 项 Core 和 35 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。Core 结果含 21 项 Clone 相关检查。macOS 和 Windows 实机对照待执行。

## 第一百八十四步 · 原版仓库移除基准

Linux 原版的仓库标签可通过右键菜单打开移除确认，表单显示目标名称和路径。Esc 关闭表单并保留当前选择。移除活动仓库 Beacon 后自动打开同一工作区的 Atlas。移除最后一个仓库后保留工作区并写入空选中项。回放核对了本地仓库目录、HEAD、index 和工作树状态。[原版确认](linux-repository-remove-baseline/tauri-remove-active-confirmation.png) · [后续选择](linux-repository-remove-baseline/tauri-remaining-repository-selected.png) · [空工作区](linux-repository-remove-baseline/tauri-removed-last-repository.png) · [回放数据](linux-repository-remove-baseline/result.json)

## 第一百八十五步 · GPUI 仓库移除

仓库标签的右键菜单打开移除确认。后台按确认时的工作区和仓库 ID 移除目录库引用，SQLite 同时清空指向该仓库的旧选中项。GPUI 保留其他仓库会话，移除活动仓库后重新检查剩余路径并选择首个可用仓库，移除最后一个后保存空选中项。标签重排后会显示当前活动标签，失效的对话框恢复焦点回到工作区选择器。[目录库操作](../../../src-tauri/core/src/infrastructure/persistence/workspace_repo.rs) · [确认对话框](../../../src-gpui/src/catalog_remove.rs) · [标签与会话选择](../../../src-gpui/src/main.rs)

Linux 回放核对了取消、移除活动仓库、移除最后一个仓库、空选中项持久化、本地 HEAD、索引、工作树状态和稳定版数据库。macOS 和 Windows 的桌面对照待执行。[移除确认](linux-repository-remove/gpui-remove-active-confirmation.png) · [后续选择](linux-repository-remove/gpui-remaining-repository-selected.png) · [空工作区](linux-repository-remove/gpui-removed-last-repository.png) · [回放数据](linux-repository-remove/result.json)

另验证移除排在前面的非活动标签会保留当前仓库，以及工作区删除期间的 Fetch、清空工作区选择后的重启恢复和其他工作区的上次选中项。Linux `make check` 及 GPUI 构建、Clippy 和测试通过。前端 417 项、Core 534 项、GPUI 36 项通过，2 项 Core 测试按配置跳过。[非活动标签回放](linux-repository-remove/gpui-active-repository-preserved.png)

## 第一百八十六步 · 原版仓库重定位基准

将隔离夹具中的 Beacon 移到新目录后，原版标出缺失标签并提供重定位操作。表单预填原路径。取消或提交无效路径后，目录库保留原引用。提交有效路径时更新同一仓库 ID 的路径，保留仓库昵称、标签顺序和当前活动的 Atlas。手动切到 Beacon 后显示原仓库历史和工作树。[预填路径](linux-repository-relink-baseline/tauri-prefilled-relink.png) · [拒绝无效路径](linux-repository-relink-baseline/tauri-rejected-path.png) · [重定位后打开仓库](linux-repository-relink-baseline/tauri-linked-repository-opens.png) · [回放数据](linux-repository-relink-baseline/result.json)

## 第一百八十七步 · GPUI 仓库重定位

缺失的仓库标签提供重定位入口，表单支持原路径预填、目录选择和手动输入。确认绑定工作区与仓库 ID，复用 Core 的路径校验及 SQLite 更新。成功后保留昵称、顺序和其他仓库的当前选中项，并释放目标仓库的旧会话。当前 Git 操作或仍有索引写入等待完成时，表单会提示重试。复核覆盖了旧写入的仓库归属和提交结果的会话归属。[表单与写入保护](../../../src-gpui/src/repository_relink.rs) · [会话更新](../../../src-gpui/src/main.rs)

Linux 核对了取消、无效路径、有效路径、切到原仓库历史和稳定版数据库隔离。无效路径提示在表单内显示。目录选择器和 macOS、Windows 桌面对照待执行。Linux `make check`、GPUI 构建、Clippy 和测试通过。前端 417 项、Core 534 项、GPUI 36 项通过，2 项 Core 测试按配置跳过。[预填](linux-repository-relink/gpui-prefilled-relink.png) · [无效路径](linux-repository-relink/gpui-rejected-path.png) · [重定位后打开仓库](linux-repository-relink/gpui-linked-repository-opens.png) · [回放数据](linux-repository-relink/result.json)

延迟的本地 Fetch 回放验证重定位写入在同步期间被拒绝，目录库保留原引用。同步结束后继续提交，原仓库 ID 更新到新路径。[写入等待提示](linux-repository-relink/gpui-busy-relink-rejected.png)

## 第一百八十八步 · 原版仓库标签排序基准

Linux 整理了右键左移、右移及鼠标拖动的回放。用菜单移动非活动的 Atlas 时，Beacon 保持选中。鼠标从 Atlas 标签按下并拖到 Beacon 另一侧后，Atlas 成为活动仓库。两种入口都会将顺序写入目录库，第二次反向操作恢复原顺序。回放同时核对了路径、仓库 ID、HEAD、索引和工作树。[排序菜单](linux-repository-order-baseline/tauri-atlas-right-menu.png) · [菜单移动后](linux-repository-order-baseline/tauri-order-swapped.png) · [鼠标拖动后](linux-repository-order-baseline/tauri-drag-order-swapped.png) · [回放数据](linux-repository-order-baseline/result.json)

## 第一百八十九步 · GPUI 仓库标签排序

右键左移、右移会保留活动仓库，边界项按当前位置禁用。鼠标拖过阈值后预览顺序，并选中可用的被拖动仓库。松开保存到原工作区。Esc 和命令面板可取消拖动，工作区菜单遮挡时标签不会接受拖动。保存期间按可见顺序导航，后台路径检查按仓库 ID 和路径回写。[排序实现](../../../src-gpui/src/repo_tabs.rs) · [工作区路径检查](../../../src-gpui/src/main.rs)

Linux 回放核对了菜单移动、来回拖动、取消释放、遮挡时的拖动以及活动仓库、Git 状态和稳定版数据库。Linux `make check`、GPUI 构建、Clippy 和测试通过。前端 417 项、Core 534 项、GPUI 36 项通过，2 项 Core 测试按配置跳过。macOS 和 Windows 桌面对照待执行。[拖动后](linux-repository-order/gpui-drag-order-swapped.png) · [Esc 取消](linux-repository-order/gpui-escape-cancels-drag.png) · [回放数据](linux-repository-order/result.json)

## 第一百九十步 · 原版添加远程仓库基准

在原版工作台中，右键 Remotes 标题可以打开添加表单。表单自动聚焦名称，输入 URL 后按 Enter 可以保存。Esc 取消后配置保持原样。Linux 回放使用本地裸仓库 URL，核对了新远程的名称和拉取 URL、其他仓库的配置、工作区引用，以及两个仓库的 HEAD、索引和工作树。[菜单](linux-add-remote-baseline/tauri-add-remote-cancel-menu.png) · [表单](linux-add-remote-baseline/tauri-add-remote-fields.png) · [保存](linux-add-remote-baseline/tauri-remote-config-saved.png) · [回放数据](linux-add-remote-baseline/result.json)

## 第一百九十一步 · GPUI 添加远程仓库

Remotes 标题的右键菜单打开名称和 URL 表单，默认聚焦名称，在 URL 输入框按 Enter 可提交。后台使用打开表单时的工作区和仓库 ID，配置写入期间占用现有 Git 写入状态。成功或报错后刷新原活动会话，远程列表独立于工作树状态读取。[菜单与表单](../../../src-gpui/src/remotes.rs) · [仓库刷新](../../../src-gpui/src/repository.rs)

Linux 回放通过了取消、保存、重名错误、切换仓库和裸仓库场景，核对了远程 URL、仓库引用、HEAD、索引、工作树和预览档案隔离。共用 libgit2 在异常配置下仍可能先写入再报错，例如读取到无效的 `fetch.prune` 值。此时 GPUI 保留错误提示并刷新配置，已写入的值仍可能留在 Git 配置中。[新远程](linux-add-remote/gpui-new-remote-visible.png) · [重名错误](linux-add-remote/gpui-duplicate-remote-rejected.png) · [裸仓库](linux-add-remote/gpui-bare-remote-visible.png) · [回放数据](linux-add-remote/result.json)

Linux `make check`、GPUI 构建、Clippy 和测试通过。前端 417 项、Core 534 项、GPUI 36 项通过，2 项 Core 测试按配置跳过。macOS 和 Windows 桌面对照待执行。

## 第一百九十二步 · 原版编辑远程仓库基准

原版从具体远程项的右键菜单打开 Edit。表单预填名称、Fetch URL 和已设置的 Push URL，空 Push URL 表示沿用 Fetch URL。Linux 回放核对了取消后配置保留，以及一次提交中分别修改两条 URL、重命名远程、迁移远程跟踪引用。原仓库与同工作区其他仓库的 HEAD、索引和工作树保持一致。[菜单](linux-edit-remote-baseline/tauri-edit-prefilled-menu.png) · [预填表单](linux-edit-remote-baseline/tauri-edit-prefilled.png) · [保存结果](linux-edit-remote-baseline/tauri-edited-remote-saved.png) · [回放数据](linux-edit-remote-baseline/result.json)

## 第一百九十三步 · GPUI 编辑远程仓库

右键单个远程打开 Edit。表单预填名称及两条 URL，清空 Push URL 后沿用 Fetch URL。在打开表单的仓库中保存；改名后刷新 Remotes、Branches 和 History。表单保留未编辑 URL 的底层配置，包括 Git URL 重写规则的别名。[菜单与表单](../../../src-gpui/src/remotes.rs) · [配置写入与回归测试](../../../src-tauri/core/src/infrastructure/git/remote.rs)

Linux 回放通过预填、Esc 取消、改名、分别更新 Fetch 和 Push URL、清除 Push URL，以及跟踪引用锁冲突后从同一表单重试。保存前检测到锁时原名称、两条 URL 和跟踪引用均保留。成功改名后跟踪引用迁到新名称。两个仓库的 HEAD、索引与工作树、工作区目录记录及稳定版数据库保持一致。[菜单](linux-edit-remote/gpui-edit-prefilled-menu.png) · [预填](linux-edit-remote/gpui-explicit-push-prefilled.png) · [锁冲突](linux-edit-remote/gpui-rename-locked.png) · [改名](linux-edit-remote/gpui-renamed-remote-visible.png) · [沿用拉取 URL](linux-edit-remote/gpui-fetch-url-inherited.png) · [回放数据](linux-edit-remote/result.json)

审查发现的同名目标、重叠配置段、目标引用和共享 fetch refspec 在写入前检查。配置和引用由 libgit2 分阶段写入，另一个进程在预检后取得锁或底层写入失败时仍可能部分完成。GPUI 在错误后刷新记录供重新检查。当前远程菜单与表单已完成 Linux 功能验证，三平台菜单与表单的布局和交互仍待逐项对照。

Linux `make check`、GPUI 格式检查、构建、Clippy 和添加远程回归通过。417 项前端、538 项 Core 和 36 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。

## 第一百九十四步 · 原版移除远程仓库基准

原版从具体远程项的右键菜单打开 Remove，确认框以远程名称为标题的一部分，说明移除配置会保留本地分支和提交。Linux 回放用同一仓库的两个远程验证 Esc 取消保留配置和跟踪引用，确认移除后仅目标远程的配置与跟踪引用消失。另一个远程的 URL 与跟踪引用，以及两仓库的 HEAD、索引、工作树和工作区目录记录保持一致。[菜单](linux-remove-remote-baseline/tauri-remove-confirmation-menu.png) · [确认框](linux-remove-remote-baseline/tauri-remove-confirmation.png) · [取消](linux-remove-remote-baseline/tauri-remove-cancelled.png) · [移除结果](linux-remove-remote-baseline/tauri-remote-removed.png) · [回放数据](linux-remove-remote-baseline/result.json)

## 第一百九十五步 · GPUI 移除远程仓库

远程项的右键菜单提供 Remove，确认框显示目标名称。取消后保留配置。确认时使用打开对话框时的仓库与远程，后台完成后刷新 Remotes、Branches 和 History。移除两项中的一项后，展开的列表继续显示另一项。[菜单和确认流程](../../../src-gpui/src/remotes.rs)

Linux 桌面回放通过 Esc 取消、锁冲突拒绝、原确认框中重试以及成功移除。核对了剩余远程的 URL 与跟踪引用、原仓库和同工作区另一个仓库的 HEAD、索引、工作树、目录库记录和稳定版数据库。[确认框](linux-remove-remote/gpui-remove-confirmation.png) · [锁冲突](linux-remove-remote/gpui-remove-locked.png) · [移除后](linux-remove-remote/gpui-unrelated-remote-visible.png) · [回放数据](linux-remove-remote/result.json)

预检拒绝会影响本地引用、其他远程跟踪引用或工作树 HEAD 的移除，识别分层上游配置和远程布尔短写。共用 libgit2 按完整的含点分支名清理上游，并跳过缺少值的分支 remote 键。回归覆盖同前缀的两个上游、分层覆盖、布尔短写、锁、共享符号引用和经工作树私有引用的 HEAD 链。libgit2 按阶段写入配置与引用，外部进程在预检之后写入或底层写入失败时仍可能部分完成。[预检与测试](../../../src-tauri/core/src/infrastructure/git/remote.rs) · [含点分支名修复](../../../src-tauri/vendor/libgit2-sys/libgit2/src/libgit2/remote.c)

Linux `make check`、GPUI 格式检查、构建、Clippy 和添加、编辑远程回归通过。417 项前端、540 项 Core 和 36 项 GPUI 测试通过，2 项 Core 测试按项目配置跳过。macOS 和 Windows 桌面对照待执行。

## 第一百九十六步 · 原版按远程 Fetch 基准

原版远程项的右键菜单提供 Fetch。Linux 回放为两个独立的本地裸仓库写入不同的分支，然后从 Beacon 的 mirror 菜单执行 Fetch。仅新增 `refs/remotes/mirror/fetch-proof`，其 OID 与测试服务器分支一致。另一个远程未生成跟踪引用，两个远程 URL、两仓库的 HEAD、索引、工作树及目录库记录保持一致。[菜单](linux-fetch-remote-baseline/tauri-fetch-menu.png) · [抓取后](linux-fetch-remote-baseline/tauri-selected-remote-fetched.png) · [回放数据](linux-fetch-remote-baseline/result.json)

## 第一百九十七步 · GPUI 按远程 Fetch

远程项的右键菜单按原版顺序提供 Fetch、Edit 和 Remove。Fetch 在现有同步链路中传入所属仓库的 ID 和该项的远程名称，认证重试继续使用此入口。结束时刷新原仓库会话，在底栏显示对应远程的成功消息或具体错误。工具栏和命令面板仍可抓取该仓库的所有远程。[菜单](../../../src-gpui/src/remotes.rs) · [同步链路](../../../src-gpui/src/repository.rs)

Linux 桌面回放从 mirror 菜单抓取，仅新增该远程的跟踪引用。无效地址的错误显示在底栏，随后可直接用工具栏 Fetch 抓取另一远程。核对两仓库的 HEAD、索引、工作树和稳定版数据库。GPUI 格式检查、构建、Clippy 和 36 项测试通过。[成功提示](linux-fetch-remote/gpui-single-remote-notice.png) · [错误提示](linux-fetch-remote/gpui-single-remote-error-notice.png) · [工具栏回归](linux-fetch-remote/gpui-both-remotes-fetched.png) · [回放数据](linux-fetch-remote/result.json)

环回 HTTP 双端回放通过从远程项打开凭证框、Esc 取消和重新提交凭证。两端的操作历史各有一次取消和一次成功，服务端处理了通过认证的 `git-upload-pack` 请求，跟踪引用前进一个提交。核对了目录库、工作树、索引及同工作区的另一个仓库。[凭证表单](linux-fetch-remote/gpui-prompt.png) · [GPUI 操作历史](linux-fetch-remote/gpui-succeeded-history.png) · [Tauri 操作历史](linux-fetch-remote/tauri-succeeded-history.png) · [认证回放数据](linux-fetch-remote/auth-result.json)

## 第一百九十八步 · 原版 Settings 入口基准

Linux 1200 × 920 回放在未选择工作区时按 `Ctrl+,` 打开 Settings。初始页面为 General，侧栏列出 General、Appearance、Network 和 SSH Keys。选择 Appearance 后显示 Theme 与 Palette，按 Esc 可回到工作台。再次使用快捷键时，Settings 从 General 打开。[首次打开](linux-settings-baseline/tauri-general.png) · [Appearance](linux-settings-baseline/tauri-appearance.png) · [再次打开](linux-settings-baseline/tauri-general-reopened.png) · [回放数据](linux-settings-baseline/result.json)

## 第一百九十九步 · GPUI Settings 入口与代理设置

原生 Settings 可从快捷键和命令面板打开，未选工作区时也可使用。空查询的命令面板首项是 Open Settings，关闭后重开回到 General。General 当前显示版本，Network 已接入 Follow system、Manual 和 Off。代理以共享 Core 校验和规范化，预览档案保存在独立的 `app_settings` 表。数据库路径入口仍使用内存应用设置。启动在线程创建前应用已存代理，运行时沿用 Core 的进程环境代理桥。[入口](../../../src-gpui/src/main.rs) · [设置页面](../../../src-gpui/src/settings.rs)

Linux 桌面回放通过三种模式、无效地址、规范化、关闭重开及进程重启。持有 SQLite 写锁时，地址保存完成后再执行排队的模式切换。已提交的写入期间按 Esc，成功后关闭。核对了稳定版数据库的校验值。GPUI 格式检查、构建、Clippy 和 36 项测试通过。General 其余设置、Appearance、SSH Keys、File 菜单入口和三平台逐项对照待补齐。[Network](linux-settings-network/gpui-network-proxy.png) · [无效地址](linux-settings-network/gpui-invalid-url.png) · [重启恢复](linux-settings-network/gpui-restarted-saved-address-display.png) · [回放数据](linux-settings-network/result.json)

## 第二百步 · 原版自动刷新设置基准

Linux 在隔离的原版档案打开 Settings → General。初始自动刷新关闭，间隔显示 5 分钟且不可编辑。启用后，按 Enter 将 0 和 1500 分别修正为 1 和 1440，清空后恢复到 5。输入 7 后点击输入框外提交。关闭自动刷新后，间隔保留为 7；重启复核了界面和 WebKit localStorage，再次启用后可继续编辑。[默认状态](linux-auto-refresh-settings-baseline/tauri-default-disabled.png) · [上限](linux-auto-refresh-settings-baseline/tauri-maximum.png) · [失焦提交](linux-auto-refresh-settings-baseline/tauri-blur-saves-interval.png) · [重启](linux-auto-refresh-settings-baseline/tauri-restart-persisted-disabled-toggle.png) · [回放数据](linux-auto-refresh-settings-baseline/result.json)

## 第二百零一步 · GPUI 自动刷新

Settings → General 的自动刷新默认关闭，间隔为 5 分钟。启用后可按 Enter 或失焦保存；间隔限制为 1–1440 分钟，清空恢复为 5。预览档案在独立的应用设置中保存开关和间隔。数据库路径入口中的设置只在当前进程生效。[设置界面](../../../src-gpui/src/settings.rs) · [持久化与调度](../../../src-gpui/src/auto_refresh.rs)

计时器在触发时读取当前工作区，更新面板并使用共享 Core 抓取可用仓库。目录只读探测会跳过过期路径，状态以工作区 ID、仓库 ID 与原路径为准回填；活动仓库消失时恢复可用选择。已超时且仍在收尾的任务只占原工作区的刷新槽。[共享抓取](../../../src-tauri/core/src/application/use_cases.rs)

Linux 桌面回放在约 60.2 秒后更新所选工作区的两个测试仓库，核对另一个工作区的跟踪引用、四个仓库的 HEAD、索引和工作树，以及稳定版数据库。禁用后重启保留间隔。只读 SQLite 回归覆盖一条过期路径与一个可用仓库，验证可用仓库仍能抓取且目录库字节一致。Linux `make check`、GPUI 格式检查、构建、Clippy 和 Network 设置回归通过。417 项前端、541 项 Core 和 37 项 GPUI 测试通过，2 项 Core 测试按配置跳过。macOS 和 Windows 回放待执行。[一分钟设置](linux-auto-refresh/gpui-saved-1.png) · [完成状态](linux-auto-refresh/gpui-refresh-status.png) · [重启](linux-auto-refresh/gpui-restart-settings.png) · [回放数据](linux-auto-refresh/result.json)

## 第二百零二步 · 原版手动刷新快捷键基准

Linux 回放在 Beacon 为当前仓库时按 `Ctrl+R`，从两个本地裸仓库分别更新该仓库的跟踪引用。同工作区的 Atlas 配有另一个远程，其跟踪引用未被更新。两仓库的 HEAD、索引、工作树和目录库记录经回放核对。[刷新后](linux-refresh-now-baseline/tauri-active-repository-fetched.png) · [回放数据](linux-refresh-now-baseline/result.json)

## 第二百零三步 · GPUI 手动刷新

工作台使用 Linux 和 Windows 的 `Ctrl+R`，以及 macOS 的 `Cmd+R`。快捷键先刷新本地面板并探测当前工作区的仓库路径。网络抓取使用按键时的活动仓库及其全部远程；已有同步任务占用时只刷新本地数据。结果刷新原仓库会话，状态栏提示按活动仓库呈现。工作台根焦点支持空工作台和控件卸载后的键盘操作，长按按下与释放状态过滤重复抓取。[快捷键](../../../src-gpui/src/main.rs) · [同步链路](../../../src-gpui/src/repository.rs) · [目录探测](../../../src-gpui/src/auto_refresh.rs)

Linux 回放通过空工作台、当前仓库的两条远程、忙时本地刷新、切库期间的延迟网络响应、长按仅发起一次 HTTP 发现请求，以及将缺失目录恢复后重新选中仓库。核对了另一个仓库的跟踪引用、两仓库的 HEAD、索引、工作树和稳定版数据库。GPUI 格式检查、构建、Clippy、37 项测试及 Network 设置回归通过。macOS 和 Windows 桌面验收待执行。[抓取完成](linux-refresh-now/gpui-refresh-completed-footer.png) · [切库期间](linux-refresh-now/gpui-atlas-while-refreshing.png) · [目录恢复](linux-refresh-now/gpui-restored-repository-after-refresh.png) · [回放数据](linux-refresh-now/result.json)

## 第二百零四步 · 原版 File 菜单的 Settings 入口基准

Linux 1200 × 920 回放在未选择工作区时打开 File。菜单依次显示 Settings、About、Check for Updates 和 Exit，Settings 行带 `Ctrl+,` 快捷键提示。用鼠标选择 Settings 后进入 General，按 Esc 关闭，再从 File 打开时仍显示 General。[File 菜单](linux-file-settings-baseline/tauri-file-menu.png) · [打开设置](linux-file-settings-baseline/tauri-general.png) · [重开](linux-file-settings-baseline/tauri-general-reopened.png) · [回放数据](linux-file-settings-baseline/result.json)

## 第二百零五步 · GPUI 菜单中的 Settings

Windows 和 Linux 的 File 菜单使用现有 Settings 动作。macOS 在应用菜单中登记 Settings，保留 GPUI 已有的系统菜单项；动作防重复登记。菜单入口、快捷键和命令面板打开同一设置窗口。独立预览档案和只读数据库入口均提供 Settings。[原生菜单](../../../src-gpui/src/workspace_edit.rs) · [工作台入口](../../../src-gpui/src/main.rs)

Linux 桌面回放在两个档案中通过鼠标菜单、键盘菜单、Esc 关闭、重开返回 General 和直接使用设置快捷键。核对了稳定版数据库与只读副本的校验值。原有工作区菜单回放、GPUI 格式检查、构建、Clippy 和 37 项测试通过。About、Check for Updates、Exit 以及菜单的三平台对照留待后续。[File 菜单](linux-file-settings/gpui-initial-file-menu.png) · [重开 General](linux-file-settings/gpui-reopened-general.png) · [只读档案](linux-file-settings/copied-reopened-general.png) · [回放数据](linux-file-settings/result.json)

## 第二百零六步 · 原版 About 基准

Linux 回放在未选工作区时从 File → About 打开独立弹窗。弹窗包含应用图标、GitWave、版本号、简介、App Data 和 GitHub。Esc 返回工作台，同一菜单可以重新打开。[菜单](linux-about-baseline/tauri-initial-about-menu-item.png) · [弹窗](linux-about-baseline/tauri-initial-about.png) · [重开](linux-about-baseline/tauri-reopened-about.png) · [回放数据](linux-about-baseline/result.json)

## 第二百零七步 · GPUI About

Windows 和 Linux 的 File 菜单及 macOS 应用菜单提供 About 动作。弹窗沿用项目图标、版本号和翻译。App Data 打开当前预览档案目录或只读数据库实际所在目录，GitHub 交给系统打开项目地址。当前版本行显示 v0.12.2，原版版本行还带有构建提交号，该差异留待对齐。[弹窗](../../../src-gpui/src/about.rs) · [只读入口](../../../src-gpui/src/data.rs)

Linux 桌面回放在独立预览档案和通过符号链接启动的只读副本上通过鼠标、键盘、Esc、重开及 Settings 菜单回归。测试用系统启动器替身核对了目录和项目 URL。稳定版和副本的数据库校验值均一致。Linux `make check`、GPUI 格式检查、构建、Clippy 和 37 项测试通过。前端 417 项、Core 541 项通过，2 项 Core 测试按项目配置跳过。macOS 和 Windows 桌面回放待执行。[弹窗](linux-about/gpui-initial-about.png) · [预览档案](linux-about/gpui-app-data-launched.png) · [只读目录](linux-about/copied-app-data-launched.png) · [GitHub](linux-about/gpui-github-launched.png) · [设置回归](linux-about/gpui-settings-regression.png) · [回放数据](linux-about/result.json)

## 第二百零八步 · 原版 File 菜单 Exit 基准

Linux 回放在未选工作区时打开 File 菜单。按 Esc 收起菜单，应用进程继续运行。重开菜单后用鼠标选择 Exit，进程自行退出，状态码为 0。[菜单](linux-exit-baseline/tauri-initial-exit-menu.png) · [Esc 收起](linux-exit-baseline/tauri-menu-dismissed.png) · [重开菜单](linux-exit-baseline/tauri-reopened-exit-menu.png) · [回放数据](linux-exit-baseline/result.json)

## 第二百零九步 · 原版未提交改动退出基准

Linux 回放从 File → Exit 发起退出。确认窗口列出当前工作区的 Atlas 和 Beacon，以及各自的 4 项与 2 项改动，另一个工作区有改动的 Aurora 未列出。点击 Cancel 后继续运行，使用系统窗口关闭操作再次弹出同一确认，按 Esc 可取消。再次打开确认并选择 Quit anyway 后，进程以状态码 0 退出。回放核对了仓库的 HEAD、暂存区和工作树。[菜单触发](linux-dirty-exit-baseline/tauri-menu-confirmation.png) · [Cancel](linux-dirty-exit-baseline/tauri-cancelled.png) · [窗口关闭触发](linux-dirty-exit-baseline/tauri-window-close-confirmation.png) · [Esc](linux-dirty-exit-baseline/tauri-escape-cancelled.png) · [回放数据](linux-dirty-exit-baseline/result.json)

## 第二百一十步 · GPUI 退出及未提交改动确认

Windows 和 Linux 的 File → Exit 与窗口关闭操作使用同一退出检查。当前工作区无改动、未选工作区或检查超过 500 毫秒时直接退出。有改动时按仓库显示名称和文件数，Cancel 或 Esc 返回工作台，Quit anyway 退出。退出扫描使用共享 Core 读取注册路径，仍在磁盘上的仓库可以纳入检查。其他对话框打开时，GPUI 保留当前对话框，关闭它后可重新请求退出。此行为及确认框按钮样式留待逐项对齐。[退出入口](../../../src-gpui/src/quit_confirm.rs) · [共享扫描](../../../src-tauri/core/src/application/use_cases.rs)

Linux 空工作台和只读目录副本回放通过，覆盖直接退出、菜单取消、窗口关闭、Esc 和确认退出。目录已恢复而副本仍标记为 Missing 的 Atlas 列入确认框，其他工作区的 Aurora 未列入。回放核对了只读副本校验值及测试仓库的 HEAD、索引和工作树。Linux `make check`、GPUI 格式检查、构建、Clippy 和 37 项测试通过，macOS 和 Windows 桌面待验收。[空工作台](linux-exit/gpui-empty-exit-menu.png) · [退出确认](linux-exit/gpui-menu-confirmation.png) · [窗口关闭触发](linux-exit/gpui-window-close-confirmation.png) · [保留 About](linux-exit/gpui-about-kept-open.png) · [空档案回放数据](linux-exit/empty-result.json) · [只读副本回放数据](linux-exit/result.json)

## 第二百一十一步 · 原版检查更新失败基准

Linux 回放使用环回代理让发布清单请求失败。启动检查失败后工作台保持正常。File → Check for Updates 打开 Settings → General，Updates 显示检查中，失败后在版本号旁显示错误。点击该页面的 Check for updates 发起新请求，右上角关闭按钮返回工作台。该回放覆盖请求失败路径。[启动](linux-update-check-baseline/tauri-startup-settled.png) · [File 菜单](linux-update-check-baseline/tauri-file-update-item.png) · [检查中](linux-update-check-baseline/tauri-manual-checking.png) · [错误](linux-update-check-baseline/tauri-inline-error.png) · [重试](linux-update-check-baseline/tauri-retry-checking.png) · [返回工作台](linux-update-check-baseline/tauri-returned-to-workbench.png) · [回放数据](linux-update-check-baseline/result.json)

## 第二百一十二步 · GPUI 手动检查更新

File → Check for Updates 打开 Settings → General 并发起检查，General 的按钮复用同一检查状态。macOS 应用菜单也登记了该动作。HTTPS 请求使用系统信任根、现有代理配置与 15 秒超时，限制清单大小，按 SemVer 比较版本。检查完成后可重试，关闭并重开 Settings 保留本次进程的结果。有较新版本时提供官方 Releases 页面入口。启动自动检查、更新弹窗与签名安装留待后续。[检查器](../../../src-gpui/src/update_check.rs) · [设置](../../../src-gpui/src/settings.rs)

Linux 回放使用实际发布清单确认 v0.12.2 显示已是最新版，并用环回代理验证检查中、连接失败、重开保留状态和再次请求。较新、较旧、预发布、构建元数据及无效版本由测试覆盖。Linux `make check`、GPUI 构建、Clippy 和 39 项测试通过。macOS 和 Windows 桌面回放待执行。[已是最新版](linux-update-check/gpui-current-version.png) · [检查中](linux-update-check/gpui-manual-checking.png) · [失败](linux-update-check/gpui-inline-error.png) · [重开](linux-update-check/gpui-reopened-error.png) · [重试](linux-update-check/gpui-retry-checking.png) · [成功回放数据](linux-update-check/current-result.json) · [失败回放数据](linux-update-check/result.json)

## 第二百一十三步 · GPUI 对话框 Fade 入场

全部 39 处应用内对话框入口通过同一函数选用 GPUI Kit 的 `DialogEntrance::Fade`，覆盖设置、命令面板、表单、提示和确认框。Kit 默认使用 180 毫秒过渡，退出沿用同一过渡，减少动态效果时直接显示。Linux 逐帧回放在 Settings 和命令面板采到了最终位置上的中间透明度帧，Esc 关闭正常。未提交改动退出回放、Linux `make check`、GPUI 构建、Clippy 和 39 项测试通过。[统一入口](../../../src-gpui/src/ui.rs) · [Settings](linux-dialog-fade/settings-entrance.png) · [命令面板](linux-dialog-fade/command-palette-entrance.png) · [回放数据](linux-dialog-fade/result.json)

## 第二百一十四步 · GPUI History 垂直滚动条

为 History 提交列表、改动文件列表、文本 Diff 和共享图片 Diff 的可滚动区域绑定 GPUI Kit 滚动条。各区域使用自己的句柄和控件标识，溢出时常驻显示，无溢出时隐藏。提交和文本行继续使用虚拟列表。[History](../../../src-gpui/src/history.rs) · [文本 Diff](../../../src-gpui/src/diff.rs) · [图片 Diff](../../../src-gpui/src/image_diff.rs)

Linux 回放用含 49 条提交、62 个改动文件、150 行文本和高图的测试仓库验证。滑块可以拖到最早提交、最后一个文件、最后一行和图片底部。文件列表与文本 Diff 独立滚动，选中短 Diff 后滑块隐藏。只读数据库副本的校验值一致。Linux `make check`、GPUI 格式检查、构建、Clippy 和 39 项测试通过。macOS 和 Windows 的桌面视觉对照待执行。[滑块显示](linux-history-scrollbars/gpui-graph-thumb-visible.png) · [文本末行](linux-history-scrollbars/gpui-diff-end.png) · [文件末项](linux-history-scrollbars/gpui-files-end.png) · [短 Diff](linux-history-scrollbars/gpui-short-diff.png) · [图片底部](linux-history-scrollbars/gpui-image-diff-end.png) · [最早提交](linux-history-scrollbars/gpui-last-commit.png) · [回放数据](linux-history-scrollbars/result.json)

## 第二百一十五步 · GPUI 启动自动检查更新

Settings → General → Updates 的自动检查开关默认开启。预览档案在自己的 `app_settings` 保存开关，只读目录入口在当前进程保存。启动读取设置，约三秒后检查。无更新和检查失败保持静默，迟到的启动请求结果不会覆盖手动检查。保存期间 Settings 显示保存中，完成后可再次关闭。有新版本时当前结果可在 Settings 查询，更新提示弹窗与签名安装留待后续。[检查与持久化](../../../src-gpui/src/update_check.rs) · [设置](../../../src-gpui/src/settings.rs)

Linux 环回代理回放验证首次启动检查、失败静默、手动检查、关闭后重启不发请求，以及重新启用后只在下次启动检查。持有 SQLite 写锁时按 Esc 保留设置窗口，释放写锁并保存后可关闭，重启确认保存值。Linux `make check`、GPUI 格式检查、构建、Clippy 和 39 项测试通过。macOS 和 Windows 桌面回放待执行。[默认开关](linux-startup-update-check/gpui-initial-settings.png) · [保存等待](linux-startup-update-check/gpui-initial-waiting-for-save.png) · [保存后关闭](linux-startup-update-check/gpui-initial-closed-after-save.png) · [重启仍关闭](linux-startup-update-check/gpui-disabled-settings.png) · [重启恢复检查](linux-startup-update-check/gpui-restarted-enabled-background-failed.png) · [回放数据](linux-startup-update-check/result.json)

## 第二百一十六步 · 原版发现新版本基准

Linux 隔离回放通过环回 HTTPS 响应提供 v0.12.3 测试清单。原版启动后自动弹出 Update available，显示当前 v0.12.2、目标版本、发布说明和 Open Releases Page。点击 Later 返回工作台，从 Settings → General 的 View update 可重新打开同一弹窗。记录的网络请求仅为发布清单，本回放覆盖 Linux 手动下载界面。[启动弹窗](linux-update-available-baseline/tauri-startup-update-dialog.png) · [Later](linux-update-available-baseline/tauri-later-returns-to-workbench.png) · [设置入口](linux-update-available-baseline/tauri-settings-view-update.png) · [重开弹窗](linux-update-available-baseline/tauri-reopened-update-dialog.png) · [回放数据](linux-update-available-baseline/result.json)

## 第二百一十七步 · GPUI 发现新版本弹窗

启动和手动检查发现新版本时，GPUI 显示当前与目标版本、发布说明、Later 和 Open Releases Page。使用固定的官方仓库路径打开相应版本说明或最新发布页。Settings → General 的 View update 使用缓存结果。其他对话框打开时保留待显示提示，Settings 在 General 可见且写入完成时允许提示。[检查与提示](../../../src-gpui/src/update_check.rs) · [设置入口](../../../src-gpui/src/settings.rs)

Linux 使用隔离 HTTPS 清单通过启动提示、键盘 Enter 激活 Later、Settings 重开、官方链接派发、Esc 回到 Settings、手动检查及 Network 切回 General 后补发提示。另验证启动检查完成时保留已有 About，关闭 About 后显示待处理提示。GPUI 构建、格式检查、Clippy、40 项 GPUI 测试及 Linux `make check` 通过。签名安装和 macOS、Windows 桌面回放待执行。[启动提示](linux-update-available/gpui-startup-update-dialog.png) · [设置重开](linux-update-available/gpui-reopened-update-dialog.png) · [手动检查](linux-update-available/gpui-manual-check-update-dialog.png) · [About 后显示](linux-update-available/gpui-pending-update-after-about.png) · [主回放数据](linux-update-available/result.json) · [已有弹窗回放数据](linux-update-available/existing-dialog-result.json)

## 第二百一十八步 · GPUI 自绘标题栏

工作台改用 GPUI Kit 的客户端标题栏，把菜单和仓库操作按钮放入同一条 40 px 顶栏。菜单和工具组承担各自的点击命中，中央留白可拖动。窄窗收起 Files 文字并压缩操作组和工作区名称。Linux 自绘关闭按钮与系统关闭请求共用未提交改动守卫。macOS 左侧为系统红黄绿按钮保留位置。桌面回放工具按客户端边界计算截图和鼠标坐标。[标题栏](../../../src-gpui/src/main.rs) · [退出守卫](../../../src-gpui/src/quit_confirm.rs) · [桌面回放](capture-startup.py)

Linux X11 客户端装饰回放通过拖动、双击最大化与还原、按钮最大化与还原、最小化、空工作台关闭，以及有未提交文件时的关闭确认。1024 × 768 窗口中三个窗口按钮可见。归一化后的 Workspace 菜单双端回放和 File → Exit 回归通过。GPUI 格式检查、构建、Clippy、40 项测试及 Linux `make check` 均通过。Windows、macOS 实机对照、Linux 按钮的 Tab 焦点和辅助技术名称，以及 Kit 在 macOS 遵循系统双击设置的差异留待验收。X11 不支持客户端装饰时由 Kit 回退到系统标题栏。[顶栏](linux-titlebar/gpui-client-decorated.png) · [最小尺寸](linux-titlebar/gpui-narrow.png) · [最大化](linux-titlebar/gpui-double-click-maximized.png) · [关闭确认](linux-titlebar/gpui-window-close-confirmation.png) · [回放数据](linux-titlebar/result.json) · [关闭回放数据](linux-titlebar/dirty-close-result.json)

## 第二百一十九步 · Linux GPUI 预览 DEB

预览包使用独立包名 `gitwave-gpui-preview` 和桌面标识 `desktop.gitwave.work.gpui-preview`。启动器用包内路径执行 `gitwave-gpui --preview-profile`。脚本按本机构建架构生成依赖和权限，随包附上日期数据、字体、图标和已核对的组件许可。GPUI preview 工作流配置了 Linux release 构建及 DEB 产物上传。运行文档注明仓库文件选择器需要对应的桌面 portal 后端。[打包脚本](../../../src-gpui/packaging/build-deb.sh) · [CI](../../../.github/workflows/gpui-preview.yml) · [运行文档](../../native-build.md)

Debian 13 amd64 用 debug 构建验过包元数据、桌面文件和安装路径。桌面回放将启动器的安装路径映射到解包目录，从该入口打开预览并经 File → Exit 退出。新预览 SQLite 通过 `quick_check`，稳定版数据库校验值一致。Linux `make check` 通过。release 产物、实际安装和发行签名交付待验收。[启动截图](linux-deb-preview/packaged-workbench.png) · [退出菜单](linux-deb-preview/packaged-exit.png) · [回放数据](linux-deb-preview/result.json)

## 第二百二十步 · Linux 预览包升级与回退演练

在隔离的 dpkg 根目录安装 `0.12.2~gpui1`，升级到 `0.12.2~gpui2`，再回退到 `0.12.2~gpui1`。每次核对包状态和实际解包的修订标记。两个测试包使用同一 debug 二进制和当前 UID/GID，以便在无 root 环境运行包事务。临时根的依赖由宿主运行环境提供。[回放数据](linux-deb-package-cycle/result.json)

升级和回退后的预览均能打开已有工作区。预览工作区、仓库路径和自动检查开关保持一致，SQLite 完整性检查通过。移除包后，执行文件随包移除，预览档案仍保留。稳定版数据库校验值一致。真实 release 包的系统安装、应用数据迁移和签名发布仍待验收。[升级前](linux-deb-package-cycle/before-upgrade-saved-workspace.png) · [升级后](linux-deb-package-cycle/after-upgrade-saved-workspace.png) · [回退后](linux-deb-package-cycle/after-downgrade-saved-workspace.png)

## 第二百二十一步 · Linux release 预览 DEB

Debian 13 amd64 完成 `cargo build --release --locked --offline`。同一 release 二进制独立生成两份 DEB，逐字节比较一致。产物 `gitwave-gpui-preview_0.12.2~gpui1_amd64.deb` 为 28,426,586 字节，SHA-256 记录在回放数据中。[打包脚本](../../../src-gpui/packaging/build-deb.sh) · [回放数据与校验值](linux-release-deb/result.json)

从解包目录映射桌面启动路径后，使用宿主运行依赖启动 release 预览。核对了运行的是包内二进制、独立预览数据库通过 SQLite `quick_check`、稳定版数据库校验值一致，并验证 File → Exit。真实系统安装、Linux AppImage 签名更新及 macOS、Windows 发行验收仍待完成。[release 启动](linux-release-deb/packaged-workbench.png) · [退出菜单](linux-release-deb/packaged-exit.png)

## 第二百二十二步 · Linux GPUI 预览 AppImage

AppImage 脚本从现有 release 二进制生成 Type 2 预览包，使用显式传入的本地 appimagetool 和 runtime。DEB 和 AppImage 共用应用二进制、图标和许可文件的安装逻辑，重构后的 release DEB 校验值与上一步一致。AppImage 的 AppRun 默认开启独立档案，也可接收 SQLite 副本路径。[打包脚本](../../../src-gpui/packaging/build-appimage.sh) · [运行文档](../../native-build.md)

Debian 13 amd64 通过 `APPIMAGE_EXTRACT_AND_RUN=1` 启动 28,043,768 字节的产物，核对了进程二进制、默认档案、SQLite `quick_check`、稳定版数据库校验值和 File → Exit。另用 SQLite backup 生成副本，通过同一 AppImage 的参数启动，副本和预览档案校验值保持不变。Linux `make check` 及 40 项 GPUI 测试通过。此次产物使用宿主运行依赖，FUSE 挂载启动、arm64、CI 产物、发行许可复核和签名更新待验收。[启动截图](linux-appimage-preview/packaged-workbench.png) · [退出截图](linux-appimage-preview/packaged-exit.png) · [回放数据与校验值](linux-appimage-preview/result.json)

## 第二百二十三步 · GPUI AppImage CI 构建与启动检查

GPUI preview 工作流在 Ubuntu 24.04 amd64 复用 release 二进制。DEB 先独立上传，AppImage 打包验证 appimagetool 的固定校验值，以及 Type 2 runtime 对应的上游签名。Xvfb 启动测试通过后上传 `gitwave-gpui-preview-appimage`。签名检查覆盖上游 runtime 的来源，GitWave 发行签名另行验收。[工作流](../../../.github/workflows/gpui-preview.yml) · [启动检查](../../../src-gpui/packaging/smoke-appimage.py)

Debian 13 amd64 本地回放工作流的下载校验和打包命令，使用上一步 release 二进制生成两种包。AppImage 在无窗口管理器的 Xvfb 会话中打开工作台，独立 SQLite 档案通过 `quick_check`，稳定版档案目录未创建。输入提前退出的程序时检查正确失败。actionlint 和 Linux `make check` 通过。GitHub runner 的实际执行和产物上传单独记录。

## 第二百二十四步 · Ubuntu release DEB 实际安装与卸载

从干净的 Ubuntu 24.04.5 LTS amd64 容器用 APT 安装 release DEB，核对了 dpkg 安装状态、文件完整性和许可文件。容器精简规则默认过滤文档，本次为 GitWave 预览包保留该目录。以普通用户在隔离的 D-Bus 与 Xvfb 会话中用 GIO 执行已安装的桌面入口，进程从 `/usr/bin/gitwave-gpui` 启动并打开独立档案。预览库通过 SQLite `quick_check`，稳定版夹具数据库校验值一致。APT 卸载移除了二进制和桌面入口，两份数据库校验值均保持不变。[安装回放](linux-ubuntu-deb-install/result.json)

Linux `make check` 和 40 项 GPUI 测试通过。真实版本之间的升级回退、实体桌面文件选择器、AppImage FUSE 挂载启动和跨平台发行仍待验收。GitHub Actions 本轮查验时仍在排队。[AppImage CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934)

## 第二百二十五步 · 新建 worktree

Repository 菜单补上 New worktree。没有打开仓库时该项禁用。表单在打开时固定 Workspace 和仓库，不跟随之后切换的活动仓库。字段与原版一致：本地起始分支、新分支名、带目录选择器的位置。分支名同时作为 worktree 名。取消和关闭不写 Git。成功后刷新分支列表，并用原版文案提示已创建。失败时对话框保持打开，显示错误，可改路径后重试。

共享实现仍先建分支再检出 worktree。无效目标路径会留下 `.git/worktrees/<name>` 管理目录；现在失败时剪除这次新建的分支和管理目录，已有分支保持不动。因此同名重试不会被上次失败挡住。起始提交按表单选择，源工作树 HEAD 不变。创建不登记为 Workspace 仓库，与原版 `addWorktree` 一致；切换到该 worktree 仍是侧栏里的后续动作。

核心测试覆盖：从 `HEAD~1` 建分支并检出、源 HEAD 仍为 `main`、无效文件路径不留下新分支、同名已有分支保留、失败后换有效路径重试成功、活动仓库切走后仍写入打开表单时的仓库且 Workspace 路径列表不变。GPUI 格式检查、Clippy 和 40 项测试通过。原版与 GPUI 的桌面点击回放、目录选择器的实机 portal，以及侧栏 worktree 列表仍待补。[表单](../../../src-gpui/src/worktree_dialog.rs) · [共享实现](../../../src-tauri/core/src/infrastructure/git/worktree.rs)

## 第二百二十六步 · Settings SSH Keys

场景：对照原版 Settings → SSH Keys。GPUI 设置原先只有 General 和 Network，没有密钥分区。

结果：设置侧栏增加 SSH Keys，文案使用原版 `ssh.json`。进入该分区时重新查询 agent。添加和测试是互斥的行内表单，不叠第二层对话框。Escape、取消，以及离开该分区，只关掉行内表单；设置对话框保持打开。取消添加会清空路径。

添加表单的占位符是 `~/.ssh/id_ed25519`。路径可手输，也可从文件选择器选一个文件。`~` 仍由共享的 `add_ssh_key` 展开。空路径不能提交。Enter 或添加按钮提交。成功后清空路径、关闭表单并刷新列表。失败时表单保持打开并显示错误，可改路径后重试。

测试表单默认主机 `github.com`、用户 `git`。成功和失败都显示原版标题，以及 ssh 的输出。

列表把 agent 不可达和 agent 为空分开。只有 Windows 显示启动服务按钮，文案与原版相同。启动请求成功后每 2 秒查询一次，最多 8 次；agent 已运行或次数用尽即停止。8 次后仍未运行时显示原版 retryHint。离开分区或再次刷新会使进行中的轮询失效。行标题优先用路径；路径为空时用 comment，再否则用 fingerprint。没有路径的身份不能删除，避免把空路径交给 `delete_ssh_key`。

GPUI 格式检查、Clippy `-D warnings` 和 42 项测试通过。其中两项覆盖轮询停止条件，以及路径、comment、fingerprint 的显示顺序。没有做设置对话框的桌面点击回放，也没有在本机执行 Windows ssh-agent 服务启动或文件选择器 portal。[分区](../../../src-gpui/src/ssh_keys.rs)

## 第二百二十七步 · 失败的 worktree 创建不再误删已有检出

场景：新建 worktree 失败时的回滚。评审指出三类误删：同名 worktree 已经存在时会把它剪除；从链接 worktree 发起时，管理目录被算到私有 gitdir 而不是公共 git 目录；名称是绝对路径时，`remove_dir_all` 会删到该路径。

结果：名称必须是单个普通路径分量，否则直接拒绝，不创建分支、不删目录。回滚只处理这次调用之前不存在的管理目录，目录位置改用 `commondir()/worktrees/<name>`，并且不跟随符号链接。已有 worktree（含其中的文件和注册信息）保持不动。这次新建的分支仍会删除。

核心测试覆盖：同名已有 worktree 在失败后仍可打开且标记文件还在、新建分支不留下；绝对路径和 `../` 名称不删除目标目录或 `config`；从链接 worktree 失败后公共管理目录被清掉，同名重试成功。`infrastructure::git::worktree::tests` 8 项通过。core 库和测试目标的 Clippy `-D warnings` 通过。[共享实现](../../../src-tauri/core/src/infrastructure/git/worktree.rs)

## 第二百二十八步 · Repository Git LFS

场景：对照原版 Repository → Git LFS。没有打开仓库时菜单项禁用。打开后是一层对话框，不执行 `git lfs` 以外的写入：安装本仓库过滤器，并增删 `.gitattributes` 里的 `filter=lfs` 规则。

结果：状态查询走共享的 `lfs_status`，跟随当前活动仓库，与原版按 Workspace 调用一致。对话框打开期间若切走活动仓库，下一次安装或跟踪会作用到新的活动仓库。`git lfs` 不在 PATH 上时显示原版提示和 `https://git-lfs.com`。已接入过滤器时显示已安装说明；否则提供安装按钮。安装成功后用原版文案提示，并刷新状态和工作区文件列表。模式列表为空时显示原文案。输入会去掉首尾空白；空白不能跟踪，并提示先输入模式。Enter 或 Track 提交。停止跟踪使用每个模式自己的无障碍名称。查询或写入失败时对话框保持打开并显示错误。查询失败会单独显示，原版在查询失败时仍显示“还没有模式”。

GPUI 格式检查、Clippy `-D warnings` 和 44 项测试通过。其中两项覆盖空白模式被拒绝，以及缺失二进制的提示包含命令名和安装地址。没有做对话框的桌面点击回放，也没有在本机安装或卸载 Git LFS 二进制。[对话框](../../../src-gpui/src/lfs_dialog.rs)

## 第二百二十九步 · Repository Git hooks

场景：对照原版 Repository → Git hooks。没有打开仓库时菜单项禁用。面板只编辑 hook 脚本，不执行它们。保存时仍由共享实现在 Unix 上把文件标成可执行。

结果：左侧列出已知客户端 hook，已存在的脚本用圆点标出，并显示解析 `core.hooksPath` 和链接 worktree 之后的实际路径。选中后读取脚本；后返回的旧读取不会覆盖新的选择。脚本相对读入内容有改动，或上一次保存失败时，保存按钮才可点。保存成功后用原版文案提示，并刷新列表。只有 `pre-commit` 且编辑区为空白时，插入示例会写入原版样例；其他 hook 的插入按钮不改内容。活动仓库切换时清空选择和编辑区并重新列表，对应原版按仓库重新挂载面板。查询和保存都跟随当时的活动仓库。查询失败会显示错误；原版查询失败时列表为空且不提示。

GPUI 格式检查、Clippy `-D warnings` 和 46 项测试通过。其中两项覆盖保存按钮的启用条件，以及示例脚本只属于 `pre-commit`。没有做对话框的桌面点击回放。[对话框](../../../src-gpui/src/hooks_dialog.rs)

## 第二百三十步 · 原生文件选择器对照

场景：原版 `PathInput` 的全部调用点，对照 GPUI 的 `prompt_for_paths`。注释写明的位置是初始化仓库、克隆目标、添加本地仓库、新建 worktree、重新关联和 SSH 密钥。

结果：这六处都有选择器。初始化、克隆、worktree 和重新关联是单选目录。添加本地仓库是多选目录，选中的路径并入列表而不是替换单个输入。SSH 密钥是单选文件，不是目录。两边都没有扩展名过滤。取消选择不改已填写的路径。选择器失败时，GPUI 把错误留在表单上；原版只把异常写到控制台，不提示。

没有在本机通过桌面 portal 点选真实目录或文件。代码路径已对齐，实机选择器回放仍未做。

## 第二百三十一步 · Repository Fetch

场景：对照原版 Repository → Fetch。没有打开仓库，或已有同步在进行时，菜单项禁用。启用时点击只对当前仓库执行获取，不打开对话框。

结果：Linux 工具栏菜单和 macOS 系统菜单都把 Fetch 放在添加本地仓库之后、Git LFS 之前。启用条件是已打开仓库且同步空闲。点击走现有 `RepoView::fetch`：没有轮询目标、已有对话框，或同步已经开始时不再发起第二次。macOS 菜单在仓库有无或同步忙闲变化时才重建，避免每次界面刷新都重设系统菜单。菜单项被禁用时动作本身也会再检查一次。

GPUI 格式检查、Clippy `-D warnings` 和 47 项测试通过。其中一项覆盖四种启用组合。没有做菜单点击回放。[菜单](../../../src-gpui/src/repository_add.rs)

## 第二百三十二步 · 外部终端与编辑器

场景：对照原版工具栏里的文件管理器、外部终端和外部编辑器。没有仓库时不能打开。第一次要在菜单里选具体程序。选成功后记住，终端和编辑器各自独立。失败不改已经记住的选择。记住的程序这次没扫到时，退回菜单。列表为空时不能启动。上一次启动还没结束时不能再点。

结果：这三项都在工具栏上。文件管理器没有仓库时禁用，点击用当前仓库打开系统文件管理器。终端和编辑器各是一组：没有可用的已记住程序时只显示菜单；选中后出现直接打开按钮，菜单标出当前项。没有仓库，或正在启动时，两个按钮都禁用，菜单打不开。打开菜单会重新扫描。还没扫完时菜单显示正在加载；结果为空时显示未发现，不能启动。启动用的是点击当时该仓库的路径。只有启动成功才写入选择。选择存在预览档案的 SQLite 里，终端和编辑器分开，重启后还在。失败会重新扫描，不改已记住的选择。

和原版有三处差别。选择不读 WebView 的 `gitwave.externalTool.*`，旧偏好迁入仍属于数据迁移。启动失败时，原版把错误留在工作区错误条里直到关掉；这里用状态提示，而且只有该仓库视图仍是活动仓库时才提示。原版列表命令失败时菜单显示加载失败；共享扫描直接返回列表，扫不到就显示未发现。

GPUI 格式检查、Clippy `-D warnings` 和 49 项测试通过。新增两项覆盖直接按钮只在已扫到的记住程序上出现，以及没有仓库或启动未结束时控件禁用。偏好读写沿用已有的布局档案测试。没有在本机点开真实终端或编辑器。[选择器](../../../src-gpui/src/external_tool_picker.rs)

## 第二百三十三步 · 认证重试与错误恢复

场景：对照原版 F012。获取、拉取、推送、克隆和删除远端分支在 HTTP 认证失败时打开一次应用内凭证框。提交后用刚输入的凭证重试一次。再失败就当作普通错误，不再弹框。关掉框按用户取消处理。用户名空白或令牌为空不能提交。记住默认勾选。后台刷新不弹框。凭证写进系统助手失败时要有提示。

结果：这些操作都走同一个凭证框。触发码是 `git.fetch_auth_failed`、`git.push_auth_failed` 和 `git.clone.auth_failed`，而且错误里必须同时带有 `remote` 和 `credential_origin`。拉取的认证失败用的是获取那条码。一次获取多个远端时，重试只打回出错的那个远端，并把凭证限制在该 `credential_origin`。已经带了凭证的重试，以及后台刷新，都不再弹框。用户名会去掉首尾空白，令牌不去掉；两者有一个为空就不能提交。记住从勾选开始。框结束时清掉令牌。关掉框记成取消，不记成失败。克隆留在表单上并显示已取消。工具栏获取、拉取和推送只写操作历史，和原版一样不另写状态行；远端菜单里的获取还会显示已取消。第二次认证失败显示短失败提示；工具栏上的获取、拉取和推送再开一个带详细错误的对话框。原版把这段详情留在工作区错误条里。成功但凭证只进了应用回退，或两边都没存上，会显示原版的两条状态。分阶段克隆失败时临时目录会被清掉，重试仍用第一次选好的目标，不需要原版那种清空目标目录再克隆。

和原版有两处差别。凭证框开着时同步保持占用，别的同步不能开始；原版在弹框前就结束了忙碌状态。子模块的更新和添加还没有迁到 GPUI。它的认证错误带的是 `url`，没有 `remote` 和 `credential_origin`，所以这个框不会为它打开。

GPUI 格式检查、Clippy `-D warnings` 和 53 项测试通过。新增四项覆盖三种认证码和两个参数、其他错误不弹框、只对第一次用户操作弹框，以及空白凭证被拒绝。没有做凭证框的桌面回放。[凭证框](../../../src-gpui/src/fetch_auth.rs)

## 第二百三十四步 · 侧栏 worktree 列表

场景：对照原版侧栏 Worktrees。列出当前仓库的 worktree，主工作树标成 main，不能切换或删除。其余行可以切换和移除。切换是把该路径加入 Workspace 并打开。只有一个 worktree 时区块默认收起，出现第二个就展开；数量跨过这个界限时恢复默认。查询或操作失败留在区块上。正在操作时按钮禁用。

结果：区块在健康、分支和贮藏之后。列表按这个仓库视图自己的路径查询，不跟随后来变成活动的另一个仓库。主工作树只显示 main。链接的 worktree 有切换和移除。路径已经在 Workspace 里时直接打开那一条，不重复添加；原版每次切换都会再插入一条。路径还不在列表里时加入并打开。标记成缺失的旧条目不会被当成已存在。移除只删 worktree，不把 Workspace 里的仓库条目一起删掉，并刷新分支列表。查询还没返回时不显示“没有 worktree”；返回空列表后才显示。点错误行只清掉操作错误，查询错误还在。

GPUI 格式检查、Clippy `-D warnings` 和 56 项测试通过。新增三项覆盖区块展开规则、只有链接的 worktree 能切换或移除，以及同一检出目录在规范化路径后视为相同。没有在桌面点选真实 worktree。[列表](../../../src-gpui/src/worktree_panel.rs)

## 第二百三十五步 · 侧栏子模块

场景：对照原版侧栏 Submodules。列出 `.gitmodules` 条目。没初始化的可以初始化。已初始化的，同步时显示更新，不一致时显示同步，并且可以停用。停用先确认，只从 `.git/config` 注销，不删检出目录。添加需要 URL 和路径，成功后暂存，不自动提交。更新和添加在认证失败时弹一次应用内凭证框。关掉框按取消处理。再失败就当作普通错误。

结果：区块在 worktree 列表之后。查询按这个仓库视图自己的路径，不跟随后来变成活动的另一个仓库。空列表在查询返回后才显示。操作失败写到状态提示，查询失败留在区块上。正在操作时按钮禁用，凭证框开着也保持禁用。提示上的名字是 URL 的主机，带端口；scp 形式和无法解析的地址保持原文。HTTP(S) 重试把凭证限制在该来源。超过同步时限会取消这次操作。成功后刷新工作区和子模块列表。

和原版有一处显示差别。关掉凭证框时，这里用和其他同步取消相同的提示；原版这条状态调用默认走成功样式。

GPUI 格式检查、Clippy `-D warnings` 和 59 项测试通过。新增三项覆盖添加前要有 URL 和路径、不一致时按钮文案是同步，以及提示主机名。核心另有一项覆盖主机名保留端口且不改 scp 地址。没有在桌面添加或更新真实子模块。[面板](../../../src-gpui/src/submodule_panel.rs)

## 第二百三十六步 · 侧栏标签

场景：对照原版侧栏 Tags。列出仓库标签。没有结果、正在查询或查询失败时，标题不能折叠。查出至少一条后默认收起，换仓库会重新收起。点一行切到历史并定位该提交。当前历史选中的提交若和标签指向同一提交，这一行高亮。右键菜单可以删除。删除先确认，成功后提示已删除并刷新列表。失败时确认框还开着就把错误留在框里；框已经关掉则单独弹出错误。两种情况都会重新查询。

结果：区块在 stash 列表之后。查询和删除都按这个仓库视图自己的路径，不跟随后来变成活动的另一个仓库。没有提交号的标签不能点开。标签管理器里创建或删除成功后，侧栏列表会刷新。

和原版有两处差别。右键菜单只有删除一项，没有把标签名再放一行列在菜单顶部。确认按钮的宽度接近原来的三比七，不是精确的弹性比例。删除进行中按钮会禁用。

GPUI 格式检查、Clippy `-D warnings` 和 62 项测试通过。新增三项覆盖高亮条件、区块何时可折叠，以及没有提交号就不能打开。没有在桌面点选或删除真实标签。[列表](../../../src-gpui/src/tag_panel.rs)

## 第二百三十七步 · 检出切换和子模块超时

场景：同一路径在 Workspace 里有一条已丢失的记录，后面还有一条可以打开的。切换 worktree 应该打开后面那条，而不是再添加一次。子模块更新或添加如果网络一直不返回，界面不能一直转圈，也不能和获取、拉取、推送叠在同一个仓库上。切到别的仓库时，隐藏的那次操作不能再弹出凭证框；切回来时，还没结束的操作要继续占住按钮。

结果：切换会跳过已丢失的同路径记录，选中后面第一条可以打开的。更新和添加登记到同步取消表，并占用同步状态。到点后界面按超时结束，后台那次 git 调用自己收尾，收尾后如果这次操作仍是最新的，再刷新列表。凭证框还开着就切走时，同步槽会放开，提交凭证也不会重试隐藏的检出。正在传输时切走只取消这次调用，不把按钮提前放开。

GPUI 格式检查、Clippy `-D warnings` 和 64 项测试通过。新增测试覆盖丢失记录后面的可用检出，以及过期或隐藏的子模块操作不再改界面。没有在桌面挂起真实的子模块克隆。

## 第二百三十八步 · 切仓库时关掉标签删除框

场景：删除确认还开着，或者删除请求还没返回，就切到另一个仓库。确认框不能留在新仓库上，进行中的删除也不能把结果丢掉。

结果：离开这个仓库时确认框会关掉。进行中的删除仍会提示结果，并刷新这个仓库的标签列表和历史图，即使它当时不在屏幕上。标签管理器里的创建和删除本来就会在写完后重载历史，侧栏只是再刷一次列表。

没有在桌面切换仓库并点删除。

## 第二百三十九步 · 侧栏恢复

场景：对照原版 Recovery。区块默认收起。列表可以看 HEAD，也可以看当前分支；没有可切换的分支时仍看 HEAD。点一条记录可以创建恢复分支，或在确认后硬重置。reset 和 amend 恢复到旧位置，其他操作恢复到新位置。默认分支名是 `recovery-` 加提交号前 7 位，空白名称不能提交。说明直接解释这一条记录。成功后刷新 reflog、分支、健康、历史和工作区。离开这个仓库时，还开着的确认框要关掉。

结果：区块在远端列表之后。查询、创建分支和硬重置都按这个仓库视图自己的路径。空的 reflog 在核心里是错误，界面显示这条错误，空状态文案只在查询成功且没有记录时出现。说明跟随界面语言。切走后，还没返回的说明不再写入；已经发出的创建和重置仍作用在原来的仓库上，并刷新那个仓库的历史和工作区。

和原版有三处差别。没有迁移说明旁边的模型预选。时间用完整绝对时间，原版是月日和时分。恢复区块在侧栏最后，它前面的 worktree、子模块和远端顺序仍与原版不同。

GPUI 格式检查、Clippy `-D warnings` 和 67 项测试通过。新增三项覆盖 reset 与 amend 取旧位置、分支范围何时使用 HEAD，以及恢复分支的默认名和空白名称。没有在桌面创建恢复分支或执行硬重置。[面板](../../../src-gpui/src/reflog_panel.rs)

## 第二百四十步 · 切仓库时关掉子模块凭证框

场景：子模块更新或添加弹出凭证框后切到另一个仓库。同步槽会放开，获取、拉取和推送看起来可以开始。凭证框如果还留在窗口上，这些操作会因为已有对话框而直接返回。提交这个留下的框也不会重试已经离开的检出。停用确认开着时切走，也会挡住新仓库的操作。

结果：离开这个仓库时，凭证框在下一帧关闭，并按取消处理，不重试隐藏的检出。停用确认同样关闭；确认按钮在仓库已经不在屏幕上时不会再停用。进行中的传输仍只取消这次调用，按钮继续禁用到它结束。

没有在桌面切换仓库并提交凭证。GPUI 格式检查、Clippy `-D warnings` 和 67 项测试通过。

## 第二百四十一步 · 导入允许的 WebView 偏好

场景：预览档案还没有自己的选择时，读一份旧版 `localStorage` 导出。允许迁入活动工作区、该工作区的活动仓库、外部终端、外部编辑器，以及 `history-details`、`history-files`、`navigator`、`changes-files`、`changes-editor` 五条分栏。预览里已经有的值要留下来。再导入一次不能改掉后来在预览里记住的工作区或编辑器。没有工作区时，单独的仓库号不能写入。稳定版数据库和传入的工作区库不能被这次导入改动。

结果：导出放在预览 `layout.db` 旁边，文件名是 `webview-preferences.json`。预览偏好打开成功后才会读它；没有这个文件就什么都不做。空白名称、无法解析的比例和非字符串值会被跳过。超出范围的分栏比例按预览自己的上下限收进档案。主题、语言、字体、自动刷新、调色板、AI 语言和工作区副本比例不在这次允许列表里，因为预览还没有对应的存储。

GPUI 格式检查、Clippy `-D warnings` 和 69 项测试通过。新增两项覆盖填入缺失值、重复导入保持新选择、没有工作区就不写入仓库，以及稳定版和副本库的字节不变。没有从正在运行的 WebView 里导出文件。[导入](../../../src-gpui/src/preferences.rs)

## 第二百四十二步 · 旧版导出允许的偏好

场景：旧版启动后，把当前 `localStorage` 里允许迁移的值写成预览能读的 `webview-preferences.json`。允许的键和预览导入用的是同一份列表：活动工作区、活动仓库、外部终端、外部编辑器，以及五条分栏。空白值不写。没有工作区时不写仓库号。主题、语言和其他未列入的键不写。文件每次按当前快照覆盖。目标不能落在稳定版数据目录里，也不能是稳定版数据库的硬链接或指向它的符号链接。

结果：文件写在预览配置目录 `GitWave-GPUI-Preview/webview-preferences.json`，和 `layout.db` 同级。旧版启动时收集这些键并调用导出命令；浏览器预览或目录不可用时，这次导出失败不影响当前会话。预览侧仍只填自己还没有的值。

核心格式检查通过，Clippy `-D warnings` 通过，新增四项测试覆盖允许列表、缺少工作区、重复导出覆盖文件，以及拒绝写入稳定版目录、硬链接和符号链接。前端两项测试覆盖同一份列表。Tauri 库通过 `cargo check` 和 Clippy `-D warnings`。没有在桌面启动旧版并核对生成的文件。[导出](../../../src-tauri/core/src/application/webview_preferences.rs)

## 第二百四十三步 · 已清除的工作区选择不再被导入盖回

场景：预览里删掉当前工作区后，活动工作区是空的，其他工作区的仓库选择还在。下次启动读到旧版导出，不能用导出里的仓库号替换这些选择，也不能把删掉的工作区恢复成活动工作区。当前工作区里忘掉的仓库同样不能被下一次导入填回去。

结果：预览只要保存或清除过工作区选择，就会记住这份选择归预览所有。之后的导入只保留已有仓库，包括明确清成空的仓库。第一次打开、档案里还没有任何选择时，仍然填入导出的工作区和仓库。

GPUI 格式检查、Clippy `-D warnings` 和 70 项测试通过。新增一项覆盖删除活动工作区后保留其他仓库、忘掉当前仓库后不被填回，以及重新打开后仍不恢复。没有在桌面启动预览核对这次导入。[导入](../../../src-gpui/src/preferences.rs)

## 第二百四十四步 · 外观偏好有了预览落点

场景：旧版导出里还有主题、界面语言、AI 语言、无衬线和等宽字体及其字号、调色板、调色板快捷键、自动刷新及间隔、自动更新，以及工作区副本比例。预览档案还没有这些值时要收下；已经有的值要留下。非法的主题、语言、调色板或快捷键不能写入。字体名称要去掉引号和会打断字体列表的字符，字号、刷新间隔和副本比例按原版上下限收进范围。自动刷新和自动更新要进入预览已经在读的设置，而且不能盖掉后来改过的值。

结果：这些键和原来的工作区、仓库、外部工具、分栏使用同一份允许列表。外观值写在预览 `layout.db` 的 `appearance` 表。自动刷新写成现有的 `auto_refresh` JSON，自动更新写成现有的 `auto_update` 字符串；设置里已经有这项时不再写入。主题、界面语言、字体、调色板、快捷键和副本比例还没有接到界面上，所以存下来的值现在不会改变窗口外观。

GPUI 格式检查、Clippy `-D warnings` 和 72 项测试通过。核心允许列表测试和前端收集测试通过。新增两项覆盖外观值的校验、保留已有主题、重新打开后仍在，以及自动刷新和自动更新只填缺失设置。没有在桌面切换主题或语言来核对界面。[导入](../../../src-gpui/src/preferences.rs)

## 第二百四十五步 · 启动时使用界面语言、AI 语言和调色板快捷键

场景：预览档案里有 `zh-CN` 或 `en` 时，窗口文案要按这个选择，而不是只看系统语言。没有这项时仍跟随系统。AI 说明和冲突解释要使用档案里的 `en`、`zh`、`ja` 或 `ko`；没有这项或值无法识别时用英语。调色板快捷键 `Mod+K`、`Mod+Shift+K`、`Mod+Alt+K` 要绑到当前平台的对应按键。

结果：语言在打开窗口前写入。已经缓存的文案不会在同一次运行里再换语言。AI 请求带上档案里的回复语言，不再把界面语言的 `zh-CN` 传给只认识 `zh` 的指令。快捷键在命令面板注册时绑定。主题、字体、调色板颜色和副本比例仍然只存在档案里。

GPUI 格式检查、Clippy `-D warnings` 和 75 项测试通过。新增三项覆盖显式界面语言优先于系统、AI 语言缺省为英语，以及三种快捷键在 macOS 和其他平台上的按键。没有在桌面切换系统语言后重启预览。[语言](../../../src-gpui/src/commit_header.rs)

## 第二百四十六步 · 启动时使用档案里的字体

场景：档案里有无衬线字体和字号时，窗口文字要用这个字体，并按字号相对网页默认 16px 缩放预览原来的 12px 根字号。没有字号或字号就是 16 时，根字号保持 12。等宽字体要排在内置 Roboto Mono 前面，原来的系统等宽回退还在。没有这些档案时，窗口外观和原来一样。

结果：根节点在有无衬线字体时设置字体，并始终按上面的比例设置字号。等宽字体在第一次使用前读档案。单独写死字号的控件不会跟着缩放。主题颜色、调色板颜色和副本比例仍然没有接到界面。

GPUI 格式检查、Clippy `-D warnings` 和 77 项测试通过。新增两项覆盖默认字号保持 12、20px 缩到 15，以及自定义等宽字体领在内置字体之前且不重复系统回退。没有在桌面核对字体回退。[字体](../../../src-gpui/src/fonts.rs)

## 第二百四十七步 · 核对 Ubuntu 预览包

场景：下载运行 [46465395934](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934) 已上传的 Ubuntu DEB 和 AppImage，核对包内容、校验值，并在本机启动。macOS 任务当时仍在排队。

结果：DEB 是 `gitwave-gpui-preview_0.12.2~gpui1_amd64.deb`，SHA-256 为 `758ba4dfe222734cc24772ad0de41064a07fa4c965c498ae478b63d36d1fbba0`。AppImage 是 `GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage`，SHA-256 为 `f9c04dec904431949700db48f9c6f23bdb07b27de4b12964a53757ae05590c1c`。两个包中的 `gitwave-gpui` SHA-256 都是 `5291b43528d4c10426a1702ed3557fdc109a3069f23e3a500fea79edc586e845`。DEB 含桌面项、图标和许可证，动态库没有缺失。桌面项和 AppImage 的 `AppRun` 都用 `--preview-profile` 启动。无参数时程序打印用法并退出码 1。DEB 和已解包的 `AppRun` 在 Xvfb 下持续运行，直到超时被结束，并各自写出 `layout.db` 和 `state.db`。日志里有 EGL DRI3 警告，没有崩溃。直接运行 AppImage 失败：本机 `/usr/bin/fusermount` 是指向 fusermount3 3.14.0 的符号链接，运行时报告找不到可用的 fusermount。Windows 任务通过了，但这次运行没有上传 Windows 安装包。macOS 构建仍未结束。挂载启动和窗口截图见下一步。

## 第二百四十八步 · AppImage 经 FUSE 挂载后启动

场景：同一份已下载的 `GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage` 在 Ubuntu 24.04 上直接挂载启动。系统自带的 fusermount3 不被 AppImage 运行时接受。CI 冒烟设置了 `APPIMAGE_EXTRACT_AND_RUN=1`，只证明解包启动。

结果：把 jammy 的 fusermount 2.9.9 放到 `PATH` 并设为 setuid root 后，运行时把它接受为挂载程序。`/proc/mounts` 出现只读项 `fuse.GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage`。窗口类名是 `desktop.gitwave.work.gpui-preview`，标题是 `GitWave · GPUI Preview`，大小 1200×800。空的预览档案显示未选择工作区。`state.db` 的 `quick_check` 为 ok。日志仍有 EGL DRI3 警告，没有崩溃。结束进程后挂载点消失。没有 setuid 的 fusermount 2.9.9 时，同一文件仍不能挂载：fusermount3 被拒绝，普通权限的 2.9.9 报告 `mount failed: Operation not permitted`。arm64、发行签名和自更新没有做。macOS 任务仍在排队，这次运行没有 Windows 安装包。随包许可见下一步。[挂载后的空档案窗口](linux-appimage-fuse/mounted-workbench.png)

## 第二百四十九步 · 核对 Ubuntu 预览包里的许可文件

场景：运行 [46465395934](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934) 的 DEB 和 AppImage 把文档目录装进 `usr/share/doc/gitwave-gpui-preview/`。这些文件应当等于打包脚本从仓库复制的原文。该提交之后，这些源文件没有改动。

结果：DEB 与 AppImage 共有的 9 个文件逐字节相同，并且等于仓库里的对应文件。`copyright` 是仓库根目录的 MIT 许可，SHA-256 为 `e8333f0da2bb463d4a0829495e48dcf8eba0e133aeb0a8fd96ba67b0a05e2e40`。其余为 Roboto Mono OFL `b489132782690f2cc1ed23ab56d7057bbb08c42573603e8e704ae2e2ea9c8216`、CLDR `65eb33419e22a297550a811b5b535f5e532f9a7e0114b516c0ea18afd53c3804`、libgit2 COPYING `e0938121c0554985fe17196ac38fc590d149268e9c46e0c0e7a2eae1354fae71`、libgit2-sys Apache `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2`、libgit2-sys MIT `378f5840b258e2779c39418f3f2d7b2ba96f1c7917dd6be0713f88305dbda397`、llhttp MIT `ebca854e0134cd256d673627c20499f42577eb74bacf08b9f25b626a73c91277`、GPUI Kit Lucide `b495047bd93a9b06913511076f504daba17d5bbeb3e0650f3bb53a4220329c57`、GPUI fast Apache `5f78a733701db49b73da93addad8cb74f816f3789ef30c3c0e959e943ecd99b4`。AppImage 另有 `AppImage-Type2-LICENSE.txt`，SHA-256 为 `aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1`，等于仓库里的同一文件；DEB 没有这份 runtime 许可。DEB 的 control 没有 License 字段，`copyright` 是 MIT 原文，不是机器可读的 Debian copyright。Type 2 许可对 musl、libfuse、squashfuse、zstd 和 zlib 只给了上游链接，没有附上那些文本。签名和自更新没有做。[打包复制](../../../src-gpui/packaging/preview-files.sh)

## 第二百五十步 · 打开已保存的工作区不再崩溃

场景：预览档案里已经有一个工作区和它的仓库。启动时应直接打开这个仓库，而不是停在空工作台。

结果：修复前，恢复面板在仓库视图还在更新时读取当前分支，进程以 `cannot read RepoView while it is already being updated` 退出。现在这次读取延后到该次更新结束之后。同一档案再次启动，窗口打开仓库 `seed`，历史里有提交 `seed`，分支是 `main`。GPUI 格式检查、Clippy `-D warnings` 和 77 项测试通过。没有在这次修复里改恢复面板的查询结果。[恢复面板](../../../src-gpui/src/reflog_panel.rs)

## 第二百五十一步 · 点开 New worktree

场景：在已打开的仓库上，从 Repository 菜单进入 New worktree。起始分支应是当前本地分支。取消不能留下分支。目录指向一个已有文件时，表单留下错误，并且不留下新分支。换一个还不存在的目录后，用同一个分支名可以创建成功。源仓库仍停在原来的分支。

结果：菜单列出 New worktree。表单的 Start from 是 `main`。输入 `should-not-exist` 后按 Escape，对话框关闭，`git branch` 仍只有 `main`。再次打开后，分支名 `replay-wt`、目录 `/tmp/gw-wt-repo/README.md` 提交失败，表单显示无法在该文件上创建目录，分支列表和工作树列表都没有变化。把目录改成 `/tmp/gw-wt-out/linked` 后创建成功：新工作树的 HEAD 是 `replay-wt`，源仓库仍是 `main`。侧栏出现这条工作树，状态栏显示已创建。目录是键入的，没有点浏览按钮，也没有打开系统文件选择器。SSH、LFS、hooks、Fetch、外部程序和凭证框的桌面回放仍未做。[菜单](linux-new-worktree-replay/menu.png) · [起始分支](linux-new-worktree-replay/dialog.png) · [取消](linux-new-worktree-replay/cancelled.png) · [失败留在表单](linux-new-worktree-replay/failed.png) · [创建成功](linux-new-worktree-replay/created.png)

## 第二百五十二步 · 点开 Settings → SSH Keys

场景：这台机器没有 ssh-agent。打开 Settings → SSH Keys，应看到未运行。用加号打开添加表单，填一个不存在的私钥。失败应留在表单上，并且不创建这个文件。Escape 只关掉行内表单，设置对话框保持打开。

结果：`Ctrl+,` 打开 Settings。点 SSH Keys 后标题是 “ssh-agent is not running”，说明要求在 macOS/Linux 上运行 `eval $(ssh-agent)`。页面没有 Windows 才有的启动按钮。点加号打开 Key path，占位符是 `~/.ssh/id_ed25519`。键入 `/tmp/gw-ssh-missing-key`。指针放在 Add 上点击，一次和两次都没有提交。从路径框 Tab 三次到 Add，再按 Space，表单留下红色错误 “ssh-agent is not running — start it … and try again”，路径还在。Escape 之后表单消失，Settings 仍停在 SSH Keys。这个路径没有被创建成文件。`ssh-add -l` 仍然报无法连接 agent。没有点浏览，也没有提交测试连接。[未运行](linux-ssh-keys-replay/section.png) · [添加表单](linux-ssh-keys-replay/add-form.png) · [已填路径](linux-ssh-keys-replay/typed.png) · [指针未提交](linux-ssh-keys-replay/pointer-add.png) · [错误留在表单](linux-ssh-keys-replay/add-error.png) · [Escape 后](linux-ssh-keys-replay/after-escape.png)

## 第二百五十三步 · 恢复列表等引用更新后再查询

场景：恢复面板为了避免在仓库更新过程中读取仓库，把当前分支的读取延后了。延后之后，第一次查询仍带着上一次的引用发出。从 HEAD 切到当前分支，或当前分支已经变了，会先查旧范围。

结果：刷新先排队，等这次更新结束后再读分支，然后只用新的引用查询。同一次更新里重复刷新只排一次。面板已经关掉时，排队的刷新不再查询。GPUI 格式检查、Clippy `-D warnings` 和 77 项测试通过。桌面点击回放未做。[恢复面板](../../../src-gpui/src/reflog_panel.rs)

## 第二百五十四步 · 点开 Repository → Git LFS

场景：测试仓库还没有 `.gitattributes`，也没有本地 LFS 过滤器。从 Repository 菜单打开 Git LFS。空白模式不能提交。填入 `*.replay-lfs` 后应写入 `.gitattributes` 并出现在列表里。去掉这一行后列表应为空。安装应只改这个仓库的本地过滤器。Escape 关闭对话框。

结果：菜单列出 LFS。对话框标题是 Git LFS，并有 “Install LFS in this repository”。路径框为空时按 Enter，表单留下 “Enter a pattern first”。键入 `*.replay-lfs` 再按 Enter，列表出现这一行，`.gitattributes` 写入 `*.replay-lfs filter=lfs diff=lfs merge=lfs -text`。指针点在 Install 文字和移除图标上没有执行。从路径框 Shift+Tab 再按 Space，列表回到 “No LFS patterns tracked yet”，文件里的那一行被删掉，但空的 `.gitattributes` 还在，工作区仍显示 1 项变更。再次打开后 Shift+Tab 再按 Space，状态变成 “LFS filters are wired into this repository”，状态栏有同样的提示。`git config --local` 出现 `filter.lfs.smudge git-lfs smudge -- %f`，没有改全局配置。Escape 之后对话框关闭。[菜单](linux-lfs-replay/menu.png) · [打开](linux-lfs-replay/opened.png) · [空白模式](linux-lfs-replay/blank.png) · [已跟踪](linux-lfs-replay/tracked.png) · [已移除](linux-lfs-replay/untracked.png) · [已安装](linux-lfs-replay/installed.png) · [关闭](linux-lfs-replay/closed.png)

## 第二百五十五步 · 点开 Repository → Git hooks

场景：测试仓库没有 `pre-commit`。从 Repository 菜单打开 Git hooks。选中 `pre-commit` 后应能插入示例。保存应写入 `.git/hooks/pre-commit` 且为可执行，不执行脚本。Escape 关闭对话框。

结果：菜单列出 Hooks。对话框标题是 Git hooks，说明只编辑、不执行，未选中时提示 “Select a hook on the left to edit it.”。Tab 再按 Space 选中 pre-commit，路径是 `Editing: /tmp/gw-wt-repo/.git/hooks/pre-commit`，并出现 Insert sample。指针点在 Insert sample 文字上没有插入，编辑区仍空，Save 仍是淡色。指针再往下一点击中按钮，编辑区出现示例脚本，Save pre-commit 变为可点。点在保存按钮文字偏下的位置后，状态栏显示 “Hook pre-commit saved”，pre-commit 行出现绿点。文件内容与示例一致，权限 0755。`git log` 仍只有 `eaeb70e seed`，脚本没有执行。Escape 之后对话框关闭。Tab 从编辑区直接到 Save，没有停在 Insert sample。[菜单](linux-hooks-replay/menu.png) · [打开](linux-hooks-replay/opened.png) · [选中](linux-hooks-replay/selected.png) · [点在文字上](linux-hooks-replay/pointer.png) · [已插入](linux-hooks-replay/sample.png) · [已保存](linux-hooks-replay/saved.png) · [关闭](linux-hooks-replay/closed.png)

## 第二百五十六步 · 点开 Repository → Fetch

场景：测试仓库先没有远端。从 Repository 菜单点击 Fetch，应走现有获取并在状态栏提示完成。再把一个本地 origin 的 main 推进一次空提交，再次获取后历史应出现该远端提交，本地 HEAD 保持不动。

结果：菜单在 Add 和 LFS 之间列出 Fetch。没有远端时点击后菜单关闭，状态栏显示 Fetched，历史仍是一条 seed。随后 `origin` 指向本地裸仓库，另一份克隆推送空提交 `fetch-replay`（`1f49f4e`）。再次点击 Fetch，状态栏仍是 Fetched，历史变成两条：`origin/main` 为 `fetch-replay`，本地 `main` 仍是 HEAD `eaeb70e seed`。工作区仍是原来的 1 项未跟踪变更，没有新的提交。没有仓库或同步进行中时的禁用，以及认证失败弹框，这次没有在桌面点开。[菜单](linux-fetch-replay/menu.png) · [没有远端](linux-fetch-replay/fetched-empty.png) · [已获取远端](linux-fetch-replay/fetched-remote.png)

## 第二百五十七步 · 点开侧栏 worktree 的切换和移除

场景：主仓库 `/tmp/gw-wt-repo` 在 `main`，另有链接工作树 `replay-wt` 在 `/tmp/gw-wt-out/linked`。Workspace 里只有主仓库。切换应把该路径加入 Workspace 并激活。移除应删掉 git worktree 和目录，但不删 Workspace 条目。

结果：主工作树一行只有蓝色 main 标记，没有切换和移除图标。replay-wt 一行有两个图标。点在切换图标正中没有反应。指针再往下一点后，标签栏出现 linked 并处于选中，历史页标题变成 replay-wt，分支 replay-wt 标着 HEAD，变更数从 1 变成 0。档案新增 `/tmp/gw-wt-out/linked`。点回 seed 标签后，HEAD 回到 main，变更数回到 1，replay-wt 一行仍在。点移除图标后，`git worktree list` 只剩主工作树，`/tmp/gw-wt-out/linked` 目录不存在，侧栏列表收起。linked 标签还在，档案里的仓库行也还在，状态仍是 active，这次没有标成 Missing。分支 replay-wt 还在。已在 Workspace 中的路径直接打开，以及丢失条目不挡住后面的检出，这次没有在桌面点开。[切换前](linux-worktree-sidebar-replay/before.png) · [已切换](linux-worktree-sidebar-replay/switched.png) · [回到主仓库](linux-worktree-sidebar-replay/back.png) · [已移除](linux-worktree-sidebar-replay/removed.png)

## 第二百五十八步 · 点开侧栏恢复面板并创建恢复分支

场景：测试仓库的 reflog 只有初始提交 `eaeb70e seed`。打开侧栏 Recovery，应看到 HEAD 范围和这一条记录。选中后可以创建恢复分支。默认名称是 `recovery-` 加上提交的前七位。创建后 HEAD 仍停在 `main`。

结果：Recovery 默认收起。点在标题上之后，范围按钮是选中的 HEAD 和 main，列表有一行 “Initial commit”，时间是 11/30/2026, 6:56:46 PM。点这一行后高亮，详情是 “Initial commit · commit (initial): seed”，下面有 Recovery branch、Reset branch here 和 AI explain。点 Recovery branch 打开 “Create recovery branch”，说明是 “Branch the current state at eaeb70e so the commits stay reachable.”，输入框预填 `recovery-eaeb70e`。点在 Create branch 文字上没有提交。指针再往下一点后对话框关闭，状态栏显示 Recovery branch "recovery-eaeb70e" created，分支列表从 LOCAL (2) 变成 LOCAL (3)，历史里的 main 从 +1 变成 +2。`git branch` 多出 `recovery-eaeb70e`，指向 `eaeb70e3c5248fdd876fa3b3c60d60080ecad717`。HEAD 仍是 main，提交历史没有新提交，未跟踪的 `.gitattributes` 还在。没有点 main 范围，没有点 Reset branch here，也没有点 AI explain。[已展开](linux-reflog-replay/opened.png) · [已选中](linux-reflog-replay/selected.png) · [创建对话框](linux-reflog-replay/dialog.png) · [已创建](linux-reflog-replay/created.png)

## 第二百五十九步 · 点开侧栏标签并删除

场景：测试仓库在 `eaeb70e` 上有附注标签 `replay-tag`。Tags 有记录时应默认收起。点开后点这一行，历史应切到该提交并选中。右键删除应先确认，确认后只去掉标签引用，提交还在。

结果：启动后 Tags 只有标题。点在标题文字上没有展开，指针再往下一点后出现 `replay-tag (eaeb70e)`。点这一行后，历史里的 seed 被选中，下方显示这次提交和 `README.md`，图上标着 `replay-tag`。这一行同时高亮。右键菜单上方是 `replay-tag`，下面是红色 Delete tag。点在 Delete tag 文字上没有打开确认。再往下一点后出现 Delete Tag，说明写着删除 `replay-tag` 且提交保留，框里也显示这个标签名。确认后对话框关闭，状态栏显示 Deleted tag replay-tag。侧栏变成 No tags yet。历史仍选中 seed 和 `README.md`，引用里不再有 `replay-tag`。`git tag` 为空，HEAD 仍是 `eaeb70e3c5248fdd876fa3b3c60d60080ecad717`，`git log` 仍是 seed。没有点没有提交号的标签，也没有在切走仓库后删除。[收起](linux-tag-replay/collapsed.png) · [已展开](linux-tag-replay/expanded.png) · [已定位](linux-tag-replay/located.png) · [右键菜单](linux-tag-replay/menu.png) · [确认删除](linux-tag-replay/dialog.png) · [已删除](linux-tag-replay/deleted.png)

## 第二百六十步 · 点开侧栏子模块的添加、停用和初始化

场景：测试仓库还没有子模块。从侧栏添加一个本地仓库 `file:///tmp/gw-sub-src`，路径 `vendor/replay`。添加应写入 `.gitmodules` 并检出，且不产生新提交。停用应先确认，只去掉 `.git/config` 里的登记，检出和 `.gitmodules` 留下。再点初始化应把 URL 写回去。

结果：侧栏显示 No submodules 和 Add submodule。点开后是 URL 和路径两个输入框。点在 URL 框里面没有聚焦，指针再往下一点后可以键入。Tab 后路径框写入 `vendor/replay`。点在 Add 文字上没有提交。再往下一点后状态栏显示 Submodule added at vendor/replay — staged, ready to commit。`.gitmodules` 含 `path = vendor/replay` 和 `url = file:///tmp/gw-sub-src`，检出里有 `README.md`。`git status` 把这两项标成已暂存，另有原来未跟踪的 `.gitattributes`。变更数从 1 变成 3。`git log` 仍是 `eaeb70e seed`。一行显示 `vendor/replay`、`e0ded9d`、Update 和 Deinit。点在 Deinit 文字上没有打开确认。再往下一点出现 “Deinit submodule vendor/replay?”，说明写着只注销 `.git/config`、检出留下。确认后状态栏显示 Submodule vendor/replay deactivated，按钮变成 Init，`git config` 不再有 `submodule.vendor/replay.url`，检出和 `.gitmodules` 还在。点在 Init 文字上没有执行。再往下一点后状态栏显示 Submodule vendor/replay initialized，按钮回到 Update 和 Deinit，配置项回到 `file:///tmp/gw-sub-src`。没有点 Update，也没有打开凭证框或切走仓库。[空列表](linux-submodule-replay/empty.png) · [表单](linux-submodule-replay/form.png) · [已填写](linux-submodule-replay/filled.png) · [已添加](linux-submodule-replay/added.png) · [确认停用](linux-submodule-replay/dialog.png) · [已停用](linux-submodule-replay/deinit.png) · [已初始化](linux-submodule-replay/init.png)

## 第二百六十一步 · 点开侧栏远端的获取、添加和删除

场景：测试仓库已有 origin，地址 `/tmp/gw-fetch-origin`。展开后应能从这一行获取，再添加第二个远端并删除。删除只去掉远端配置，本地提交留下。

结果：启动后 Remotes 收起。点开后 origin 的地址是 `/tmp/gw-fetch-origin`。右键菜单标题是 origin，下面是 Fetch、Edit… 和红色 Remove。点在 Fetch 文字上没有获取，再往下一点打开了 Edit remote "origin"，推送地址是空占位，没有保存。Tab 再按 Space 后状态栏显示 Fetched from origin。HEAD 仍是 main，`git log` 仍是 `eaeb70e seed`。收起时右键标题出现 Add remote。表单名称自动聚焦，两个框都空时 Add 是浅色。填入 `replay-remote` 和 `file:///tmp/gw-fetch-origin` 后回车，状态栏显示 Remote "replay-remote" added，两行都在。随后右键点在 replay-remote 名称附近，打开的却是 origin 的删除确认。点在红色 Remove 按钮内部后，状态栏显示 Remote "origin" removed。`git remote` 只剩 replay-remote。历史从两条变成 End of history · 1 commit，本地 HEAD 仍是 `eaeb70e`。只剩一条时区块再次收起，右键标题仍是 Add remote。展开后点在 URL 一行上，菜单标题才是 replay-remote。同样确认后状态栏显示 Remote "replay-remote" removed，`git remote` 为空。再用这个表单加回 origin，地址 `/tmp/gw-fetch-origin`，状态栏显示 Remote "origin" added。HEAD 仍是 `eaeb70e seed`，工作区仍是暂存的子模块和未跟踪的 `.gitattributes`。没有改推送地址，也没有打开凭证框。删掉 origin 后跟踪引用要再获取才会回到历史里，这次没有再获取。[收起](linux-remotes-replay/collapsed.png) · [已展开](linux-remotes-replay/expanded.png) · [行菜单](linux-remotes-replay/menu.png) · [编辑未保存](linux-remotes-replay/edit.png) · [已获取](linux-remotes-replay/fetched-keep.png) · [标题菜单](linux-remotes-replay/remove-menu.png) · [添加表单](linux-remotes-replay/add-form.png) · [已填写](linux-remotes-replay/add-filled.png) · [已添加](linux-remotes-replay/added.png) · [误选 origin](linux-remotes-replay/remove-dialog.png) · [origin 已删](linux-remotes-replay/removed.png) · [replay-remote 菜单](linux-remotes-replay/row-menu.png) · [确认删除](linux-remotes-replay/remove-replay.png) · [已删除](linux-remotes-replay/removed-replay.png) · [origin 加回](linux-remotes-replay/origin-restored.png)

## 第二百六十二步 · 点开 Stash 的保存、查看、应用和删除

场景：工具栏 Stash 应能把本地改动存成一条 stash。侧栏应能查看差异、应用后保留，以及确认后删除。删除只去掉 stash，工作区文件留下。HEAD 不应改变。

结果：工作区里有暂存的子模块目录 `vendor/replay` 时，工具栏 Stash 打开 Save stash，消息框已聚焦，Stage new files 已勾选。回车提交 `replay-stash` 后弹出错误：不能从 `vendor/replay` 创建 blob，因为它是目录。表单还在，`git stash list` 为空，暂存内容没变。把这次暂存移开，只留未跟踪的 `.gitattributes` 和 `replay-note.txt` 后，同样提交成功。状态栏显示 Saved stash。`git stash list` 是 `stash@{0}: On main: replay-stash`。变更数从 2 变成 0。HEAD 仍是 `eaeb70e seed`。侧栏出现这一行和短哈希 `562a574`，下面是 View、Apply、Apply & delete 和红色 Delete。点 View 打开详情，列出这两个未跟踪文件。点在 `replay-note.txt` 文字下方后，右侧显示绿色的 `replay stash note`。点在详情里的 Apply 文字上没有执行。再往下一点后状态栏显示 Stash applied，提示写着应用并保留。两个文件回到工作区，stash 还在。工作区不干净时再点侧栏 Apply，对话框标题是 Working copy has uncommitted changes，说明有 2 处未提交改动、应用可能冲突，并写着这条 stash 的名字。Escape 关掉，没有点 Continue。点侧栏 Delete 打开 Delete stash@{0}?，列出 `stash@{0} · On main: replay-stash` 和 `2 files: .gitattributes, replay-note.txt`，并写着界面里不能撤销。点在红色 Delete this stash 下方确认后，状态栏显示 Stash deleted。侧栏回到只有 Stash 标题。`git stash list` 为空。`replay-note.txt` 仍是 `replay stash note`，`.gitattributes` 还在。HEAD 仍是 `eaeb70e seed`。没有点 Apply & delete。测完已把子模块暂存和检出恢复，工作区回到原来的暂存子模块加未跟踪 `.gitattributes`。[空列表](linux-stash-replay/empty.png) · [已填写](linux-stash-replay/form-filled.png) · [子模块保存失败](linux-stash-replay/error.png) · [已保存](linux-stash-replay/saved.png) · [文件差异](linux-stash-replay/detail-file.png) · [已应用](linux-stash-replay/applied.png) · [工作区不干净](linux-stash-replay/dirty.png) · [确认删除](linux-stash-replay/delete-dialog.png) · [已删除](linux-stash-replay/deleted.png)

## 第二百六十三步 · 点开侧栏分支的新建、切换提示和删除

场景：本地已有 `main`、`recovery-eaeb70e` 和 `replay-wt`，HEAD 是 main。从一条非当前分支新建本地分支，当前检出应保持不变。工作区不干净时切换应先询问，不确认就不能改 HEAD。删除只去掉新建的分支。

结果：点在 recovery-eaeb70e 的文字上，打开的菜单标题是 main。Checkout 在当前分支上。菜单还有 Push to 'origin'…、New Branch…、New Tag…、Tracking…、Rename…、Delete 和 Copy Branch Name。同时历史选中 seed，详情是 README.md，指针旁的提示是完整提交号。再往下一点，菜单标题变成 replay-wt，并多出 Merge into current、Rebase current onto this 和 Interactive rebase。Tab 两次向下后打开 New branch from "replay-wt"。说明写着在这个提交上建本地分支，当前分支保持检出。回车提交 `replay-branch` 后，状态栏显示 Created branch replay-branch from replay-wt。LOCAL 从 3 变成 4。`git branch` 多了这一条，HEAD 仍是 main，工作区仍是暂存的子模块和未跟踪的 `.gitattributes`。`git log` 仍是 `eaeb70e seed`。再打开 replay-branch 的菜单，Checkout 后出现 Switch to replay-branch?，说明有 3 个未提交文件，可以选择 Discard 或 Stash & switch。没有点这两个按钮。HEAD 仍是 main。同一菜单打开 Delete Branch，分支名是 replay-branch，Also delete corresponding remote branch 没有勾选。点在红色 Delete 下方确认后，状态栏显示 Deleted replay-branch。LOCAL 回到 3。`git branch` 只剩 main、recovery-eaeb70e 和 replay-wt。HEAD 仍是 main，工作区未变。没有点 Push、New Tag、Tracking、Rename、Merge 或 Rebase。[选中当前分支](linux-branch-replay/selected.png) · [当前分支菜单](linux-branch-replay/menu.png) · [replay-wt 菜单](linux-branch-replay/menu-low.png) · [新建表单](linux-branch-replay/create-filled.png) · [已创建](linux-branch-replay/created.png) · [replay-branch 菜单](linux-branch-replay/checkout-menu.png) · [切换提示](linux-branch-replay/checkout.png) · [确认删除](linux-branch-replay/delete-form.png) · [已删除](linux-branch-replay/deleted.png)

## 第二百六十四步 · 点开工具栏终端和编辑器

场景：工具栏 Terminal 应列出本机终端，并在当前仓库目录里打开。选中后应记住这个选择，按钮改成这个名字。Editor 在没有受支持编辑器时应只显示禁用说明。打开终端不应改仓库。

结果：点 Terminal 后菜单只有 Xfce Terminal。点这一项后出现标题为 Terminal 的窗口，提示符是 `ubuntu@cursor:/tmp/gw-wt-repo$`。进程命令是 `/usr/bin/xfce4-terminal --working-directory /tmp/gw-wt-repo`，里面的 bash 工作目录也是 `/tmp/gw-wt-repo`。启动时有一条会话管理器未设置的警告，窗口仍然出现。预览布局库 `external_tools` 写入 `terminal|xfce4-terminal`。按钮文字变成 Xfce Terminal，再打开下拉菜单时这一项旁边是 Current。点这个名字会再开一个终端，命令和工作目录相同。点 Editor 后菜单只有禁用的 No supported editor detected，没有启动编辑器。没有点 Files，也没有打开凭证框。`git status` 仍是暂存的子模块和未跟踪的 `.gitattributes`，HEAD 仍是 `eaeb70e seed`。同一时间 Actions run 46465395934 的 macOS 任务仍是 queued，Windows 任务此前已成功，这次运行没有 Windows 安装包。[终端菜单](linux-terminal-replay/menu.png) · [已打开](linux-terminal-replay/launched.png) · [记住的选择](linux-terminal-replay/current.png) · [没有编辑器](linux-terminal-replay/editor.png)

## 第二百六十五步 · 点开获取的凭证框

场景：本地 HTTP 远端在未认证时返回 401。工具栏 Fetch 应弹出一次凭证框。空着不能提交。取消记住钥匙串后，错误口令只重试这一次，不再弹框。正确口令应完成获取，并且不写入 git credential。关掉后再获取应再问一次。取消应记入操作历史。HEAD 和工作区不应改变。

结果：加上 `auth-replay` 指向 `http://127.0.0.1:8765/repo.git` 后，点工具栏 Fetch，对话框标题是 Authentication required，说明写着远端 auth-replay。用户名框已聚焦。记住钥匙串默认勾选。Save and retry 是浅色。填入用户名 `replay` 和一串口令，点在说明文字上后勾选消失，按钮变成实心蓝色。点在 Save and retry 文字上没有提交。点在按钮下沿后，凭证框关掉，没有第二次 Authentication required。错误对话框写着 Fetch failed: too many redirects or authentication replays; class=Http (34)，状态栏是红色的 Fetch failed。换正确口令、仍不勾选记住后，同样点在按钮下沿，状态栏变成绿色的 Fetched。`git branch -r` 出现 `auth-replay/main`、`auth-replay/recovery-eaeb70e` 和 `auth-replay/replay-wt`，都指向 `eaeb70e`。HEAD 仍是 main，`git log` 仍是 `eaeb70e seed`。`git credential fill` 读不到这个地址的用户名。再次点 Fetch，空表单又出现，记住钥匙串恢复成勾选。点 Cancel 后对话框关掉，状态栏没有改成 Cancelled。点开操作历史，最新一条是 seed Fetch Cancelled。测完已执行 `git remote remove auth-replay`，跟踪引用随之消失，origin 仍是 `/tmp/gw-fetch-origin`。工作区仍是暂存的子模块和未跟踪的 `.gitattributes`。[空表单](linux-credential-replay/empty.png) · [错误口令](linux-credential-replay/filled-wrong.png) · [不再询问](linux-credential-replay/error.png) · [正确口令](linux-credential-replay/filled-ok.png) · [已获取](linux-credential-replay/fetched.png) · [再次询问](linux-credential-replay/prompt-again.png) · [已取消](linux-credential-replay/cancelled.png) · [操作历史](linux-credential-replay/history.png)

## 第二百六十六步 · 点开新建 worktree 的目录选择器

场景：Repository → New worktree 的目录按钮应打开本机文件夹选择器。取消后 Location 仍是占位符。选中一个真实目录后，该路径应写进 Location。随后关掉表单，不创建分支或 worktree。HEAD 和工作区不应改变。

结果：点文件夹图标后出现标题为 Open Folder 的 portal 对话框，接受按钮写着 Create worktree。当前是 Recent 时这个按钮是浅色。点 Cancel 后选择器关掉，Location 仍是 Path for the new worktree。在地址栏键入 `/tmp/gw-pick-dir` 再按回车，对话框还在，当前目录没有改。点侧栏 Desktop 后面包屑变成 gw-wt-home / Desktop，再点 Create worktree，选择器关掉，Location 变成 `/tmp/gw-wt-home/Desktop`。按 Escape 关掉 Create Worktree。`git branch` 仍是 main、recovery-eaeb70e、replay-wt，`git worktree list` 仍只有 `/tmp/gw-wt-repo` 的 main。工作区仍是暂存的子模块和未跟踪的 `.gitattributes`。初始化、克隆、添加本地仓库、重新关联和 SSH 密钥的选择器这次没有点开。[打开表单](linux-file-picker-replay/form.png) · [选择器](linux-file-picker-replay/screen.png) · [取消后](linux-file-picker-replay/after-cancel.png) · [当前目录](linux-file-picker-replay/desktop.png) · [路径已写入](linux-file-picker-replay/filled.png) · [已关闭](linux-file-picker-replay/dismissed.png)

## 第二百六十七步 · 点开其余文件选择器

场景：初始化、克隆、添加本地仓库应打开文件夹选择器。取消后已有路径不变。选中目录后路径写回表单，关掉表单不应创建或登记仓库。SSH 密钥应打开文件选择器，选中文件后写入路径，关掉表单不应调用 ssh-add。

结果：初始化的目录按钮打开 Open Folder，接受按钮写着 Initialize new repo。点 Cancel 后 Location 仍是 `/Users/me/projects/new`。再选侧栏 Desktop 并确认，Location 变成 `/tmp/gw-wt-home/Desktop`，Create 变成实心。按 Escape 关掉。`/tmp/gw-wt-home/Desktop` 没有 `.git`。克隆的目标路径同样写成这个目录，URL 仍空着，Clone 保持浅色，没有开始克隆。添加本地仓库后，Selected (1) 列出这个目录，输入框占位符仍是 `/Users/me/projects/existing`，按钮写成 Add 1 repositories。Escape 关掉后档案仍是原来的两条仓库，没有把 Desktop 登记进去。SSH Keys 的加号打开添加表单，占位符是 `~/.ssh/id_ed25519`。文件按钮打开 Open File，接受按钮写着 Add SSH key。选中 `/tmp/gw-wt-home/Desktop/replay-key` 后路径写入表单。Escape 只关掉添加表单，设置仍停在 SSH Keys，没有点 Add。这个文件内容是 `not-a-key`，不是私钥。重新关联没有出现：被删掉的 worktree 行状态仍是 active。测试连接这次没有点。HEAD 仍是 `eaeb70e`，工作区未变。[初始化取消](linux-picker-sites/init-cancel.png) · [初始化已选](linux-picker-sites/init-filled.png) · [初始化选择器](linux-picker-sites/init-chooser.png) · [克隆已选](linux-picker-sites/clone-filled.png) · [添加已选](linux-picker-sites/add-filled.png) · [添加已关](linux-picker-sites/add-closed.png) · [密钥表单](linux-picker-sites/ssh-form.png) · [密钥选择器](linux-picker-sites/ssh-chooser.png) · [密钥已选](linux-picker-sites/ssh-filled.png) · [密钥已关](linux-picker-sites/ssh-after.png)

## 第二百六十八步 · 点开 SSH 测试连接

场景：Settings → SSH Keys 的测试按钮应打开主机和用户表单。填入本机地址后运行，应把 ssh 的结果留在表单上。没有 ssh-agent 时页面仍应说明 agent 未运行。

结果：点信号图标后表单出现，Host 预填 github.com，User 预填 git。点在 Host 文字上没有聚焦；再往下一点后 Ctrl+A 换成 `127.0.0.1`，Tab 再 Ctrl+A 把用户换成 `replay`。Tab 到 Run test 再按 Space，粉红结果写着 Failed，下面是 `ssh: connect to host 127.0.0.1 port 22: Connection refused`。页面下方仍是 ssh-agent is not running。没有点 Close，也没有添加密钥。HEAD 和工作区未变。[空表单](linux-ssh-test-replay/empty.png) · [已填写](linux-ssh-test-replay/filled.png) · [连接被拒](linux-ssh-test-replay/failed.png)

## 第二百六十九步 · 点开重新关联

场景：被删掉的 worktree 目录不存在，但档案里的状态仍是 active。启动后内存里的路径检查应把标签标成缺失，右键应出现 Relink。打开表单不应改档案。目录选择器取消后，预填路径应留着。关掉表单不应把仓库指到新目录。

结果：等待启动检查后，linked 标签比 seed 淡。右键后提示是 `linked — missing, right-click to relink`。菜单是 Move Left、Move Right、Relink… 和红色 Remove。点 Relink… 打开标题 Relink "/tmp/gw-wt-out/linked"。路径框预填 `/tmp/gw-wt-out/linked`，Relink 按钮是实心蓝色。没有点这个按钮。Tab 再按 Space 打开 Open Folder，侧栏有 Home、Desktop 和 workspace，接受按钮写着 Relink。对选择器按 Escape 后选择器关掉，路径框仍是 `/tmp/gw-wt-out/linked`，对话框还在。再按 Escape 关掉表单。档案里这一行的路径仍是 `/tmp/gw-wt-out/linked`，status 仍是 active。该目录仍不存在。没有选新目录，也没有提交。HEAD 和工作区未变。[缺失菜单](linux-relink-replay/menu.png) · [预填表单](linux-relink-replay/form.png) · [目录选择器](linux-relink-replay/chooser.png) · [取消后](linux-relink-replay/after-cancel.png) · [已关闭](linux-relink-replay/closed.png)

## 第二百七十步 · 把 Tide 强调色接到界面

场景：档案里的 `gitwave-palette` 为 tide 时，预览应使用原版浅色 Tide 强调色。没有这项，或值是 native-blue，或值无法识别时，保持原来的蓝色。主题表面、深色主题和工作区副本比例不在这一步。

结果：外观表写入 tide 后启动。选中的 seed 标签下划线是 `#1a8f8a`，这一带有 114 个该颜色的像素，没有 `#0485f7`。历史里的 main 标记也是这个青色。测完已删除这条外观记录，表恢复为空。单元测试覆盖 tide、native-blue、缺省和无法识别的值。GPUI 79 项测试通过，Clippy 在 `-D warnings` 下通过。深色主题、Tide 的画布和侧栏，以及工作区副本比例，仍然没有接到界面。运行 46465395934 的 macOS 任务从 16:45 UTC 排队到 21:02 UTC 复查时仍未开始。[Tide 窗口](linux-tide-accent/tide.png)

## 第二百七十一步 · 两份不同构建的升级、中断重试和回退

场景：隔离的 dpkg 根里先安装 GitHub Actions 的 release 包 `0.12.2~gpui1`，再升级到另一份实际构建。升级应能停在已解包、尚未配置，随后配置完成。回退后应回到前一份二进制。每一版都要打开同一份预览档案。卸载后执行文件消失，档案仍可读。

结果：CI 包里的 `gitwave-gpui` 校验值是 `5291b43528d4c10426a1702ed3557fdc109a3069f23e3a500fea79edc586e845`。当前调试二进制经打包脚本去掉调试符号后，控制文件版本从 `0.12.2~gpui1` 改成 `0.12.2~gpui2`，校验值是 `fbca0342e1afd09232b0a77621c4235049bf764553fbcddb07a48a34be836386`。两份二进制不同。先安装 CI 包，状态是 `install ok installed`。预览档案写入工作区 Replay 和仓库 seed，路径 `/tmp/gw-wt-repo`。CI 二进制打开后历史显示 seed，分支 main 指向 `eaeb70e`。`dpkg --unpack` 换成 `0.12.2~gpui2` 后，状态是 `install ok unpacked`，安装目录里的二进制已经是新校验值。`dpkg --configure` 之后状态变成 `install ok installed`。新二进制打开同一档案，侧栏在 Remotes 下面还能看到 Tags、Worktrees、Submodules 和 Recovery，历史仍是 seed。`--force-downgrade` 装回 CI 包后，校验值回到 CI 包，窗口又打开 seed，可见侧栏停在 Remotes。卸载后隔离根里没有 `gitwave-gpui`。预览库 `quick_check` 为 ok，工作区和仓库行不变。这次使用的私有家目录里没有稳定版 `GitWave` 目录。依赖检查被强制跳过，因为隔离根没有 libc 等包记录，运行时用的是宿主库。没有在解包写到一半时杀掉 dpkg。`gpui2` 不是第二份 CI release 产物，两个包都没有签名。系统级安装两份 release、以及签名后的升级回退，仍待验收。测试仓库仍是 `eaeb70e`，工作区未提交。[升级前](linux-deb-version-cycle/before-upgrade.png) · [升级后](linux-deb-version-cycle/after-upgrade.png) · [回退后](linux-deb-version-cycle/after-downgrade.png) · [回放数据](linux-deb-version-cycle/result.json)

## 第二百七十二步 · 空凭证按钮跟随 Tide

场景：档案是 tide 时，凭证框在用户名或令牌为空时仍显示主按钮，但颜色应是浅 Tide，而不是原来的浅蓝。填满后的实心强调色不在这一步点开。关掉框不应保存凭证，也不应改仓库。

结果：空表单的 Save and retry 有 7991 个 `#83c0be` 像素，没有 `#78b9ee`，也没有实心的 `#0485f7`。用户名框的焦点边框是 Tide。按 Escape 关掉对话框，没有提交。随后删掉临时远端 `auth-replay` 和 tide 外观记录。origin 仍是 `/tmp/gw-fetch-origin`。HEAD 仍是 `eaeb70e`，工作区未变。GPUI 格式检查、Clippy `-D warnings` 和 80 项测试通过。[空凭证框](linux-tide-disabled/empty.png)

## 第二百七十三步 · 浅色 Tide 的窗口和侧栏表面

场景：档案是 tide 时，窗口、侧栏、历史内容区、工具栏和它们的分隔线应使用原版浅色 Tide 表面。没有这项时应保持现在的灰。深色主题、文字色和对话框不在这一步。

结果：未设置调色板时，侧栏主色是 `#ececee`（14072 像素），历史区是 `#f8f8f8`，分隔线是 `#dbdbdd`（680 像素），工具栏抬起色是 `#f4f4f5`（892 像素）。写入 tide 后，侧栏和历史区都是 `#f4f6f8`，分隔线变成 `#d5dce2`（同样 680 像素），工具栏是 `#eef1f4`（同样 892 像素）。选中行仍是原来的 `#d5e2ef`。测完已删除这条外观记录。对话框、深色主题和 Tide 文字色没有改。GPUI 格式检查、Clippy `-D warnings` 和 82 项测试通过。[原来的灰](linux-tide-surface/native.png) · [浅色 Tide](linux-tide-surface/tide.png)

## 第二百七十四步 · 浅色 Tide 的文字色

场景：档案是 tide 时，工作台里原来的主文字、次文字和弱文字应换成原版浅色 Tide 的三档。没有这项时应保持现在的灰。深色主题和对话框表面不在这一步。

结果：未设置调色板时，窗口里有 19 个 `#1b1b1d`、115 个 `#55555b`、11 个 `#85858b`，没有 Tide 的三档。写入 tide 后，这三档分别变成 19 个 `#1b2228`、115 个 `#4a5560`、11 个 `#7a8692`，原来的三档像素为 0。测完已删除这条外观记录。深色主题和对话框表面没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[原来的灰字](linux-tide-text/native.png) · [浅色 Tide](linux-tide-text/tide.png)

## 第二百七十五步 · 浅色 Tide 的对话框表面

场景：档案是 tide 时，新建 worktree 对话框的底色、边框和内层卡片应使用原版浅色 Tide 的抬起色、分隔线和画布色。没有这项时应保持现在的灰。这一步不提交创建。菜单和悬停不在这一步。

结果：未设置调色板时，对话框区域有 73920 个 `#f4f4f5`、50866 个 `#ececee`、1590 个 `#dbdbdd`，没有 `#eef1f4`、`#f4f6f8` 或 `#d5dce2`。写入 tide 后，分别是 73920 个 `#eef1f4`、50858 个 `#f4f6f8`、1586 个 `#d5dce2`，原来的三色为 0。按 Escape 关掉对话框。`git worktree list` 仍只有 `/tmp/gw-wt-repo`，分支仍是 main、recovery-eaeb70e、replay-wt。测完已删除这条外观记录。菜单、悬停，以及没有自设底色的确认框没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[原来的灰](linux-tide-dialog/native.png) · [浅色 Tide](linux-tide-dialog/tide.png)

## 第二百七十六步 · 浅色 Tide 的菜单

场景：档案是 tide 时，工具栏 Repository 菜单和侧栏分支菜单的底色应使用原版浅色 Tide 的抬起色。没有这项时，工具栏菜单保持现在的白，分支菜单保持现在的灰。这一步不点菜单项。菜单边框、悬停和没有自设底色的确认框不在这一步。

结果：未设置调色板时，Repository 菜单区域有 21513 个 `#ffffff`，没有 `#eef1f4`。写入 tide 后，同一区域有 22066 个 `#eef1f4`，没有 `#ffffff`。分支菜单在原来的档案里有 46363 个 `#f4f4f5` 和 696 个 `#cbcbcf`；tide 后底色换成同样 46363 个 `#eef1f4`，`#f4f4f5` 为 0，边框仍是 696 个 `#cbcbcf`。按 Escape 关掉菜单。分支仍是 main、recovery-eaeb70e、replay-wt，没有点 Delete。测完已删除这条外观记录。悬停和没有自设底色的确认框没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[原来的工具栏菜单](linux-tide-menu/native-menu.png) · [Tide 工具栏菜单](linux-tide-menu/tide-menu.png) · [原来的分支菜单](linux-tide-menu/native-context.png) · [Tide 分支菜单](linux-tide-menu/tide-context.png)

## 第二百七十七步 · 搜索框焦点边跟随浅色 Tide

场景：档案是 tide 时，搜索提交对话框里的输入框获得焦点后，边框应和底色一样用抬起色，只留强调色外圈。改之前焦点边写死成原来的 `#f4f4f5`，会在 Tide 底色上多出一圈灰。没有设置调色板时，底色和边框都仍是 `#f4f4f5`，外圈仍是原来的蓝。这一步不输入搜索词，也不改仓库。

结果：输入框区域（280,365）–（920,412）。改之前 Tide 有 1228 个 `#f4f4f5`、24965 个 `#eef1f4`、2532 个 `#1a8f8a`。改之后 `#f4f4f5` 为 0，`#eef1f4` 变成 26213，强调色仍是 2532 个 `#1a8f8a`。未设置调色板时同一区域有 26221 个 `#f4f4f5` 和 2532 个 `#0485f7`，没有 `#eef1f4`。测完已删除这条外观记录。悬停和没有自设底色的确认框没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-search/tide-before.png) · [Tide](linux-tide-search/tide-after.png) · [原来的蓝](linux-tide-search/native.png)

## 第二百七十八步 · 浅色 Tide 的悬停

场景：档案是 tide 时，侧栏未选中的 Changes 行在指针悬停时应使用原版浅色 Tide 的次表面 `#e6ebef`。没有这项时，这一行保持现在的 `#dfdfe1`。这一步不点击，所以仍停在 History。按下态和没有自设底色的确认框不在这一步。

结果：Changes 行区域有 6410 个悬停像素。未设置调色板时它们是 `#dfdfe1`，没有 `#e6ebef`。写入 tide 后同样是 6410 个 `#e6ebef`，`#dfdfe1` 和 `#dfdfdf` 都是 0。指针只停在这一行上，History 仍是选中项。测完已删除这条外观记录。按下态 `#d2d2d4` 和没有自设底色的确认框没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[原来的灰](linux-tide-hover/native-nav.png) · [浅色 Tide](linux-tide-hover/tide-nav.png)

## 第二百七十九步 · 浅色 Tide 的菜单边框

场景：档案是 tide 时，侧栏分支菜单的边框应使用原版浅色 Tide 的默认边 `#c5cdd4`。没有这项时边框保持 `#cbcbcf`。这一步不点菜单项。按下态和没有自设底色的确认框不在这一步。

结果：分支菜单区域（80,260）–（360,560）。改之前 Tide 有 696 个 `#cbcbcf`，没有 `#c5cdd4`，底色是 46363 个 `#eef1f4`。改之后 `#cbcbcf` 为 0，`#c5cdd4` 是 696，底色仍是 46363 个 `#eef1f4`。未设置调色板时同一区域有 696 个 `#cbcbcf` 和 46363 个 `#f4f4f5`，没有 `#c5cdd4`。按 Escape 关掉菜单。分支仍是 main、recovery-eaeb70e、replay-wt，没有点 Delete。测完已删除这条外观记录。按下态 `#d2d2d4` 和没有自设底色的确认框没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-border/tide-before.png) · [Tide](linux-tide-border/tide-after.png) · [原来的灰](linux-tide-border/native.png)

## 第二百八十步 · 浅色 Tide 的确认框

场景：子模块移除、reflog 和标签删除的确认框原来没有自设底色，量到的是白 `#ffffff`，不是灰。档案是 tide 时，这三处应使用抬起色 `#eef1f4` 和分隔线 `#d5dce2`。没有这项时底色应是现在对话框的 `#f4f4f5`，边框是 `#dbdbdd`。这一步打开子模块移除确认框，按 Escape 关掉，不点 Deinit。

结果：确认框区域改之前，两种档案都有 76433 个 `#ffffff`。改之后 Tide 有 76192 个 `#eef1f4` 和 1168 个 `#d5dce2`，白只剩 19 个。未设置调色板时同一区域有 76192 个 `#f4f4f5` 和 1172 个 `#dbdbdd`，白同样只剩 19 个。按 Escape 关掉对话框。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`，没有执行 deinit。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前的白](linux-tide-confirm/tide-before.png) · [Tide](linux-tide-confirm/tide-after.png) · [原来的抬起色](linux-tide-confirm/native-after.png)

## 第二百八十一步 · 浅色 Tide 的选中行

场景：侧栏 History 和当前分支行的选中底色，原来是强调色 `#0485f7` 以 10% 叠在画布 `#ececee` 上，得到 `#d5e2ef`。档案是 tide 时，同一叠法用浅色强调色 `#1a8f8a` 和画布 `#f4f6f8`，得到 `#deeced`。没有这项时仍是 `#d5e2ef`。这一步不点击，历史详情仍是未选中提交。选中行悬停 `#c9ddf0`、焦点 `#dbeaf7` 和按下态不在这一步。

结果：History 行区域（0,59）–（226,91）有 6805 个选中像素。当前分支行（0,246）–（226,286）有 8188 个。改之前 Tide 这两处都是 `#d5e2ef`，没有 `#deeced`。改之后同样是 6805 和 8188 个 `#deeced`，`#d5e2ef` 为 0。未设置调色板时改之后仍是 6805 和 8188 个 `#d5e2ef`，没有 `#deeced`。没有点历史提交，详情仍写着 No commit selected。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-selection/tide-before.png) · [Tide](linux-tide-selection/tide-after.png) · [原来的蓝](linux-tide-selection/native-after.png)

## 第二百八十二步 · 浅色 Tide 的选中悬停

场景：当前分支行在选中后再把指针放上去，原来的悬停是 `#c9ddf0`。档案是 tide 时，这一层应是浅色强调色 `#1a8f8a` 以 15% 叠在画布 `#f4f6f8` 上，得到 `#d3e7e7`。没有这项时仍是 `#c9ddf0`。这一步只移动指针，不点击。焦点 `#dbeaf7` 和按下态不在这一步。

结果：当前分支行区域（0,230）–（226,310）。改之前 Tide 有 7950 个 `#c9ddf0`，没有 `#d3e7e7`。改之后同样是 7950 个 `#d3e7e7`，`#c9ddf0` 为 0。未设置调色板时改之后仍是 7950 个 `#c9ddf0`，没有 `#d3e7e7`。没有点击，分支仍是 main、recovery-eaeb70e、replay-wt。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-select-hover/tide-before.png) · [Tide](linux-tide-select-hover/tide-after.png) · [原来的蓝](linux-tide-select-hover/native-after.png)

## 第二百八十三步 · 浅色 Tide 的未选中悬停

场景：未选中的分支行在指针放上去时，原来的悬停是 `#f4f4f5`。原版这一层是抬起色。档案是 tide 时，它应是 `#eef1f4`。没有这项时仍是 `#f4f4f5`。这一步只把指针放在 recovery 行上，不点击。同一抬起色也接到历史文件栏、差异行号、差异工具栏、提交标题、图片缺失标记、未选中标签行、空列表标题和跟踪分支字段。标签删除框里的名称条和 reflog 说明原来用的是画布色，复选框也不是这一层，这三处没有改。按下态和焦点不在这一步。

结果：recovery 行顶部（0,286）–（226,296），文字和指针都不在这一带。改之前 Tide 有 2260 个 `#f4f4f5`，没有 `#eef1f4`。改之后同样是 2260 个 `#eef1f4`，`#f4f4f5` 为 0。未设置调色板时改之后仍是 2260 个 `#f4f4f5`，没有 `#eef1f4`。指针落在这一行的下半段，所以下半段没有计入。没有点击。分支仍是 main、recovery-eaeb70e、replay-wt。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。历史文件栏、差异和提交标题这一步没有打开。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-row-hover/tide-before.png) · [Tide](linux-tide-row-hover/tide-after.png) · [原来的灰](linux-tide-row-hover/native-after.png)

## 第二百八十四步 · 浅色 Tide 的工具栏按钮边

场景：工具栏右侧的 Stash、Fetch、Pull、Push，以及终端和编辑器按钮，原来的边是 `#dbdbdd`。原版这一层是分隔线。档案是 tide 时，它应是 `#d5dce2`。没有这项时仍是 `#dbdbdd`。这一步不点击按钮。对话框、输入框和复选框上还写着 `#dbdbdd` 的边不在这一步。

结果：工具栏右侧区域（700,0）–（1200,16）。改之前 Tide 有 374 个 `#dbdbdd`，没有 `#d5dce2`。改之后同样是 374 个 `#d5dce2`，`#dbdbdd` 为 0。未设置调色板时改之后仍是 374 个 `#dbdbdd`，没有 `#d5dce2`。没有点击。分支仍是 main、recovery-eaeb70e、replay-wt。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-toolbar/tide-before.png) · [Tide](linux-tide-toolbar/tide-after.png) · [原来的灰](linux-tide-toolbar/native-after.png)

## 第二百八十五步 · 浅色 Tide 的菜单分隔线

场景：分支菜单里名称和操作之间的分隔线原来是 `#dbdbdd`。原版这一层是分隔线。档案是 tide 时，它应是 `#d5dce2`。没有这项时仍是 `#dbdbdd`。这一步打开分支菜单后按 Escape，不点菜单项。同一分隔线也接到差异工具栏、提交标题、历史文件标题、变更区分隔、图片差异、钩子空点、LFS 行、reflog 卡片、修订栏、设置侧栏和变基列表。输入框、复选框和设置图标格仍是原来的 `#dbdbdd`。

结果：分隔线在 y=326、x 从 123 到 274。改之前 Tide 有 152 个 `#dbdbdd`，没有 `#d5dce2`。改之后同样是 152 个 `#d5dce2`，`#dbdbdd` 为 0。未设置调色板时改之后仍是 152 个 `#dbdbdd`，没有 `#d5dce2`。按 Escape 关掉菜单，没有点 Delete。分支仍是 main、recovery-eaeb70e、replay-wt。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。差异、提交和设置这一步没有打开。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-separator/tide-before.png) · [Tide](linux-tide-separator/tide-after.png) · [原来的灰](linux-tide-separator/native-after.png)

## 第二百八十六步 · 浅色 Tide 的子模块表单边

场景：侧栏「Add submodule」展开的表单原来边框是 `#dbdbdd`。原版这一层是分隔线。档案是 tide 时，它应是 `#d5dce2`。没有这项时仍是 `#dbdbdd`。这一步点开表单后按 Escape，不点 Add。同一条边也接到贮藏详情的外框、分隔和标题，以及标签对话框里的名称条。贮藏和标签这一步没有打开。SSH 测试表单在原版是默认边，不在这一步。

结果：侧栏区域（0,540）–（226,680）。改之前 Tide 有 602 个 `#dbdbdd`，没有 `#d5dce2`。改之后同样是 602 个 `#d5dce2`，`#dbdbdd` 为 0。未设置调色板时改之前和改之后都是 602 个 `#dbdbdd`，没有 `#d5dce2`。按 Escape 关掉表单，没有点 Add。分支仍是 main、recovery-eaeb70e、replay-wt。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-subform/tide-before.png) · [Tide](linux-tide-subform/tide-after.png) · [原来的灰](linux-tide-subform/native-after.png)

## 第二百八十七步 · 浅色 Tide 的未聚焦输入框

场景：保存贮藏的消息框在失去焦点时原来是 `#dbdbdd`。原版输入框的边是默认边，不是分隔线。档案是 tide 时，它应是 `#c5cdd4`。没有这项时是 `#cbcbcf`，不再是 `#dbdbdd`。这一步打开保存贮藏，按 Tab 移开焦点，再按 Escape。没有点 Save Stash。同一条默认边也接到凭证框、分支名称、标签名称，以及 SSH 测试表单的外框。这四块这一步没有打开。

结果：输入框区域（380,320）–（820,380）。改之前 Tide 有 860 个 `#dbdbdd`，没有 `#c5cdd4`。改之后同样是 860 个 `#c5cdd4`，`#dbdbdd` 为 0。未设置调色板时改之前是 860 个 `#dbdbdd`，改之后是 860 个 `#cbcbcf`。按 Escape 关掉对话框。`git stash list` 仍是空的。分支仍是 main、recovery-eaeb70e、replay-wt。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-field/tide-before.png) · [Tide](linux-tide-field/tide-after.png) · [默认边](linux-tide-field/native-after.png)

## 第二百八十八步 · 浅色 Tide 的未勾选复选框

场景：保存贮藏里「Stage new files」取消勾选后，方块底色原来是 `#f4f4f5`。原版这一层是抬起色。档案是 tide 时，它应是 `#eef1f4`。没有这项时仍是 `#f4f4f5`。边改接到默认边，但这一像素和周围混在一起，没有整像素可数。这一步点开保存贮藏，点一下复选框取消勾选，再按 Escape。没有点 Save Stash。删除分支对话框里的远程复选框用了同一块底色，这一步没有打开。

结果：方块区域（384,400）–（408,422）。改之前 Tide 有 124 个 `#f4f4f5`，没有 `#eef1f4`。改之后同样是 124 个 `#eef1f4`，`#f4f4f5` 为 0。未设置调色板时改之前和改之后都是 124 个 `#f4f4f5`，没有 `#eef1f4`。按 Escape 关掉对话框。`git stash list` 仍是空的。分支仍是 main、recovery-eaeb70e、replay-wt。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-check/tide-before.png) · [Tide](linux-tide-check/tide-after.png) · [原来的灰](linux-tide-check/native-after.png)

## 第二百八十九步 · 浅色 Tide 的标签名称条

场景：删除标签对话框里的名称条原来是 `#f4f4f5`。原版这一层是画布色。档案是 tide 时，它应是 `#f4f6f8`。没有这项时是 `#ececee`，不再是 `#f4f4f5`。这一步先补上 `replay-tag`，点开 Tags，右键打开菜单，再点 Delete tag 打开确认框，然后按 Escape。没有点红色的 Delete。测完用 `git tag -d` 去掉这个临时标签。reflog 说明也是画布色，这一步没有打开。

结果：名称条里没有文字的一段（418,394）–（779,397）。改之前 Tide 有 1448 个 `#f4f4f5`，没有 `#f4f6f8`。改之后同样是 1448 个 `#f4f6f8`，`#f4f4f5` 为 0。未设置调色板时改之前是 1448 个 `#f4f4f5`，改之后是 1448 个 `#ececee`。按 Escape 关掉对话框。`git tag` 测完是空的。分支仍是 main、recovery-eaeb70e、replay-wt。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-tagchip/tide-before.png) · [Tide](linux-tide-tagchip/tide-after.png) · [画布色](linux-tide-tagchip/native-after.png)

## 第二百九十步 · 浅色 Tide 的设置选中项

场景：设置侧栏里当前选中的 General 原来是 `#e0edf9`，文字是 `#006ec9`。原版选中项是强调色以 10% 叠在表面上，文字用强调色。档案是 tide 时，底色应是 `#deeced`，文字是 `#1a8f8a`。没有这项时底色是 `#d5e2ef`，文字是 `#0485f7`。这一步按 Ctrl+, 打开设置，指针移开，再按 Escape。没有改自动刷新，也没有点检查更新。悬停仍是原来的 `#e0edf9`。代理模式卡片仍是原来的蓝。命令面板和钩子列表的选中底色也还是 `#e0edf9`，原版那两处是次表面，不在这一步。

结果：General 行里没有文字的一段（216,178）–（382,185）。改之前 Tide 有 1336 个 `#e0edf9`，没有 `#deeced`。改之后同样是 1336 个 `#deeced`，`#e0edf9` 为 0。未设置调色板时改之前是 1336 个 `#e0edf9`，改之后是 1336 个 `#d5e2ef`。文字里整像素的 `#006ec9` 从 3 个变成 0。Tide 的强调色 `#1a8f8a` 在这一行多出 3 个，未设置调色板时 `#0485f7` 多出 3 个，其余笔画和周围混在一起。按 Escape 关掉设置。分支仍是 main、recovery-eaeb70e、replay-wt。`git tag` 仍是空的。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-setrail/tide-before.png) · [Tide](linux-tide-setrail/tide-after.png) · [选中色](linux-tide-setrail/native-after.png)

## 第二百九十一步 · 浅色 Tide 的命令选中行

场景：命令面板打开后，第一行 Open settings 原来是 `#e0edf9`。原版选中行是次表面。档案是 tide 时，它应是 `#e6ebef`。没有这项时是 `#dfdfdf`。这一步按 Ctrl+K 打开面板，指针移开，再按 Escape。没有按 Enter，所以没有执行命令。钩子列表的选中底色仍是 `#e0edf9`，悬停仍是 `#ececee`，不在这一步。设置侧栏的悬停和代理卡片也还是原来的蓝。

结果：Open settings 行里没有文字的一段（336,137）–（861,140）。改之前 Tide 有 2104 个 `#e0edf9`，没有 `#e6ebef`。改之后同样是 2104 个 `#e6ebef`，`#e0edf9` 为 0。未设置调色板时改之前是 2104 个 `#e0edf9`，改之后是 2104 个 `#dfdfdf`。按 Escape 关掉面板。分支仍是 main、recovery-eaeb70e、replay-wt。`git tag` 仍是空的。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-command/tide-before.png) · [Tide](linux-tide-command/tide-after.png) · [次表面](linux-tide-command/native-after.png)

## 第二百九十二步 · 浅色 Tide 的设置选中悬停

场景：设置侧栏里当前选中的 General，指针停在上面时，悬停会盖住选中底色，变成 `#e0edf9`。原版选中项没有另一套悬停底色。档案是 tide 时，指针停在上面仍应是 `#deeced`。没有这项时仍是 `#d5e2ef`。未选中项的悬停仍是原来的 `#e0edf9`，因为原版的强调色 5% 没有单独的色值。这一步按 Ctrl+, 打开设置，指针停在 General 上，再按 Escape。没有改自动刷新，也没有点检查更新。

结果：General 行里没有文字、也没有指针的一段（216,158）–（382,161）。改之前 Tide 有 668 个 `#e0edf9`，没有 `#deeced`。改之后同样是 668 个 `#deeced`，整窗的 `#e0edf9` 从 6034 个变成 0。未设置调色板时改之前是 668 个 `#e0edf9`，改之后是 668 个 `#d5e2ef`，整窗的 `#e0edf9` 也是 0。按 Escape 关掉设置。分支仍是 main、recovery-eaeb70e、replay-wt。`git tag` 仍是空的。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-sethover/tide-before.png) · [Tide](linux-tide-sethover/tide-after.png) · [选中色](linux-tide-sethover/native-after.png)

## 第二百九十三步 · 浅色 Tide 的钩子行

场景：Git hooks 左侧选中的一行原来是 `#e0edf9`。指针停在下一行时，那一行是 `#ececee`。原版选中和未选中悬停都是次表面。档案是 tide 时，两处都应是 `#e6ebef`。没有这项时是 `#dfdfdf`。这一步从 Repository 打开 Git hooks，Tab 两次再按 Space，选中的是 `prepare-commit-msg`。指针先移开，再停到下一行 `commit-msg` 上，然后按两次 Escape。没有点 Insert sample，也没有保存。

结果：选中行里没有文字的一段（360,250）–（427,258）。改之前 Tide 有 612 个 `#e0edf9`，没有 `#e6ebef`。改之后同样是 612 个 `#e6ebef`，整窗的 `#e0edf9` 为 0。未设置调色板时改之前是 612 个 `#e0edf9`，改之后是 612 个 `#dfdfdf`。下一行同样的一段（360,280）–（427,288），指针停在上面时，改之前 Tide 有 612 个 `#ececee`。改之后是 612 个 `#e6ebef`。未设置调色板时改之后是 612 个 `#dfdfdf`。按 Escape 关掉对话框。没有写出 `prepare-commit-msg`。`pre-commit` 的修改时间仍是测这一步之前。分支仍是 main、recovery-eaeb70e、replay-wt。`git tag` 仍是空的。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[改之前](linux-tide-hookrow/tide-before.png) · [Tide](linux-tide-hookrow/tide-after.png) · [次表面](linux-tide-hookrow/native-after.png) · [悬停之前](linux-tide-hookrow/tide-hover-before.png) · [悬停](linux-tide-hookrow/tide-hover-after.png) · [悬停次表面](linux-tide-hookrow/native-hover-after.png)

## 第二百九十四步 · 浅色 Tide 的历史选中行

场景：History 里还没点提交时，seed 这一行用内容区的底色。点中之后用历史选中色。它叠在历史面板上。档案是 tide 时，面板和画布同色，所以这一行是 `#deeced`。没有这项时，历史面板是 `#f8f8f8`，选中行是 `#dfedf8`，侧栏选中仍是 `#d5e2ef`。这一步点在 seed 行文字右边的空白处，指针再移开。另一次把指针留在这一行上。没有打开行菜单。HEAD 仍是 `eaeb70e`。这一步没有改代码。

结果：空白一段（400,96）–（699,111）。Tide 点之前是 4800 个 `#f4f6f8`，没有 `#deeced`。点之后是 4800 个 `#deeced`。未设置调色板时，点之前是 4800 个 `#f8f8f8`，点之后是 4800 个 `#dfedf8`，这一段里没有 `#d5e2ef`。整窗的 `#d5e2ef` 仍是 14995，`#dfedf8` 从 577 个变成 25280 个。指针留在 Tide 的这一行上时，同一段仍是 4800 个 `#deeced`。HEAD 仍是 `eaeb70e`。分支仍是 main、recovery-eaeb70e、replay-wt。`git tag` 仍是空的。测完已删除这条外观记录。按下态 `#d2d2d4` 没有改。[点之前](linux-tide-history/tide-before.png) · [Tide](linux-tide-history/tide-after.png) · [历史选中色](linux-tide-history/native-after.png) · [指针停在行上](linux-tide-history/tide-hover.png)

## 第二百九十五步 · 浅色 Tide 的代理卡片

场景：设置里打开 Network。Ctrl+, 先到 General，再点侧栏 Network。请求点是 (300, 238)，指针尖端大约在请求点上方 23px，点中的是 Network，选中底色在 y 196–235。然后指针移到 (20, 20)。没有点三张卡片，所以没有写入代理模式。当前是 Follow system，第一张选中，Manual 和 Off 未选中。网页里选中卡片是强调色边加 `bg-accent/5`，未选中卡片只有默认边，底色跟着对话框的抬起色。`accent/5` 没有对应色，选中底色留着原来的 `#e0edf9`。

结果：选中卡片内部空白（413,187）–（595,190）是 732 个像素，改之前和改之后都是 `#e0edf9`，整窗仍是 10098 个。未选中第一张（606,187）–（787,190）是 728 个像素，第二张（798,187）–（980,190）是 732 个。Tide 从 `#eaeaea` 变成 `#eef1f4`，未设置调色板时变成 `#f4f4f5`。顶边 y=179：选中 x=420–588 共 169 个，从 `#0088ff` 变成 Tide `#1a8f8a`、未设置时 `#0485f7`。未选中 x=613–780 共 168 个，x=805–973 共 169 个，从 `#dbdbdd` 变成 Tide `#c5cdd4`、未设置时 `#cbcbcf`。Tide 整窗的 `#eaeaea`、`#0088ff` 和 `#dbdbdd` 都变成 0。`#1a8f8a` 从 3 个变成 433 个，多出来的 430 个是卡片边。`#c5cdd4` 整窗 858 个，等于改之前的 `#dbdbdd`。未设置调色板时，`#eaeaea` 从 21018 个变成 8 个，这 8 个在 y=123–132，不在卡片上。`#dbdbdd` 从 3944 个变成 3086 个，少掉的 858 个是两张未选中卡片的边。`#0485f7` 整窗是 433 个。测完已删除这条外观记录。选中底色仍是 `#e0edf9`。未选中卡片悬停时的强边没有改，指针也没有停在卡片上。按下态 `#d2d2d4` 没有改。[Tide 改之前](linux-tide-proxy/tide-before.png) · [Tide](linux-tide-proxy/tide-after.png) · [未设置改之前](linux-tide-proxy/native-before.png) · [未设置](linux-tide-proxy/native-after.png)

## 第二百九十六步 · 浅色 Tide 的关闭按钮悬停

场景：工具栏点 Stash，打开保存贮藏对话框。关闭按钮停在标题右上角，静止时已经是次表面。指针移到这个按钮上。请求点是 (809, 290)，尖端大约在请求点上方 23px，落在按钮里。没有点 Save，也没有按 Enter。网页关闭按钮的悬停是 `bg-default-hover`，档案把它收成抬起色。原来的 `#d2d2d4` 是这一层悬停，不是按下缩放。

结果：按钮里原来的 245 个 `#d2d2d4`，Tide 改之后全部是 `#eef1f4`，未设置调色板时全部是 `#f4f4f5`。整窗的 `#d2d2d4` 从 245 个变成 0。`git stash list` 仍是空的，HEAD 仍是 `eaeb70e`。测完已删除这条外观记录。局部暂存对话框的关闭按钮用了同一层悬停，这次没有打开。深色主题没有改。[Tide 悬停之前](linux-tide-close/tide-before-hover.png) · [Tide](linux-tide-close/tide-after-hover.png) · [未设置悬停之前](linux-tide-close/native-before-hover.png) · [未设置](linux-tide-close/native-after-hover.png)

## 第二百九十七步 · 浅色 Tide 的变更文件选中行

场景：侧栏点 Changes，请求点是 (100, 129)。再点未暂存的 `.gitattributes` 文件名，请求点是 (400, 168)。没有点状态字母，也没有点 Stage All 或 Commit。选中行停在变更栏里，父层是面板。网页这一行是 `bg-accent/10`。历史提交的选中色就是强调色 10% 叠在面板上：Tide `#deeced`，未设置调色板时 `#dfedf8`。原来的 `#dcebf7` 不是这一层。点完指针移开，所以记的是静止选中，不是悬停。

结果：行区域（234,127）–（577,158）。原来的 10602 个 `#dcebf7`，Tide 改之后全部是 `#deeced`，未设置调色板时全部是 `#dfedf8`。整窗的 `#dcebf7` 变成 0。未设置调色板时侧栏选中色 `#d5e2ef` 仍是 14873 个，和这一行的 `#dfedf8` 分开。`.gitattributes` 仍是未跟踪，`.gitmodules` 和 `vendor/replay` 仍是已暂存。HEAD 仍是 `eaeb70e`。测完已删除这条外观记录。历史文件树的选中行仍是 `#dcebf7`，它的父层是抬起色，这一步没有打开。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-filerow/tide-before.png) · [Tide](linux-tide-filerow/tide-after.png) · [未设置改之前](linux-tide-filerow/native-before.png) · [未设置](linux-tide-filerow/native-after.png)

## 第二百九十八步 · 浅色 Tide 的滚动条滑块

场景：工作区差异原来不滚动，长文件会被裁掉，滑块也就不出现。这一步让它和历史差异一样带上滚动条。临时写入 160 行的 `replay-scroll.txt`，侧栏点 Changes，请求点 (100, 129)，再点这一行的文件名，请求点 (400, 200)。没有点状态字母，也没有点 Stage All。指针随后移开。网页滑块是 `--color-scrollbar-thumb`，浅色 Tide 是 `#b4bec6`，未设置调色板时是 `#b9b9bd`。悬停时的强边没有改。

结果：滑块在 x=1189–1194、y=136–242，共 634 个像素。改颜色之前，两种档案都是 `#b9b9bd`。改之后 Tide 这 634 个全部是 `#b4bec6`，整窗的 `#b9b9bd` 变成 0。未设置调色板时这 634 个仍是 `#b9b9bd`。测完删除了 `replay-scroll.txt`。工作区回到 `.gitmodules`、`vendor/replay` 已暂存，`.gitattributes` 未跟踪。HEAD 仍是 `eaeb70e`。历史列表和图片差异用同一个滑块，这次内容不够长，没有单独打开。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-scroll/tide-before.png) · [Tide](linux-tide-scroll/tide-after.png) · [未设置改之前](linux-tide-scroll/native-before.png) · [未设置](linux-tide-scroll/native-after.png)

## 第二百九十九步 · 浅色 Tide 的合并横幅底边

场景：另建 `/tmp/gw-merge-repo`，`main` 与 `other` 在 `note.txt` 上冲突，`MERGE_HEAD` 还在。预览档案临时把 seed 的路径指到这个仓库，截完后把档案字节恢复。回放仓库 `/tmp/gw-wt-repo` 没有被改。没有点 Resolve，也没有点 Abort merge。网页横幅是 `border-b border-border-subtle`，也就是分隔线。

结果：底边在 y=59，整行 1199 个像素。Tide 改之前是 `#dbdbdd`，整窗只有这一行。改之后这 1199 个是 `#d5dce2`，整窗的 `#dbdbdd` 变成 0。未设置调色板时改前改后都是 1199 个 `#dbdbdd`，整窗仍是 9745。冲突面板和变基暂停条里其余的 `#dbdbdd` 没有打开。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-banner/tide-before.png) · [Tide](linux-tide-banner/tide-after.png) · [未设置改之前](linux-tide-banner/native-before.png) · [未设置](linux-tide-banner/native-after.png)

## 第三百步 · 浅色 Tide 的冲突面板

场景：仍用 `/tmp/gw-merge-repo` 的合并冲突。预览档案临时把 seed 指到这个仓库。点 Resolve，请求点 (1036, 63)，再点左侧 `note.txt`，请求点 (80, 190)。没有点 Abort merge，没有点 Mark resolved，也没有点 Explain。截完后把档案字节恢复。回放仓库没有被改。网页面板是 `bg-bg-panel`，分隔线是 `border-border-subtle`，三栏缝也是这条分隔线。

结果：Tide 改之前，面板底色有 277965 个 `#f8f8f8`，分隔线有 4722 个 `#dbdbdd`：标题底边 y=144 是 1199 个，下面三条 y=189、230、276 各 945 个。改之后整窗 `#f8f8f8` 和 `#dbdbdd` 都是 0，这 277965 个变成 `#f4f6f8`，这 4722 个变成 `#d5dce2`。未设置调色板时改前改后都是 277965 个 `#f8f8f8` 和 10007 个 `#dbdbdd`。选中的文件行仍是 `#dfe7f0`，6672 个像素，没有对应色值。说明栏的左边没有打开。变基暂停条没有打开。`MERGE_HEAD` 还在。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-conflict/tide-before.png) · [Tide](linux-tide-conflict/tide-after.png) · [未设置改之前](linux-tide-conflict/native-before.png) · [未设置](linux-tide-conflict/native-after.png)

## 第三百零一步 · 浅色 Tide 的变基暂停条

场景：在回放仓库的 `.git` 里放了一份无法解析的 `gitwave-interactive-rebase.json`，让暂停条出现。没有点 Continue，也没有点 Discard。截完后删掉这份文件。回放仓库的暂存状态和 HEAD 没有变。网页暂停条是 `border-b border-border-subtle`。暂停条本身没有单独的底色，底边才是这条分隔线。

结果：Tide 改之前，底边 y=62 是 1199 个 `#dbdbdd`，整窗也只有这 1199 个。改之后这 1199 个变成 `#d5dce2`，整窗 `#dbdbdd` 是 0，`#d5dce2` 从 8618 增到 9817。未设置调色板时改前改后都是整窗 9817 个 `#dbdbdd`，其中 y=62 是 1199 个。没有点 Continue 或 Discard。暂停文件已删除。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-rebase/tide-before.png) · [Tide](linux-tide-rebase/tide-after.png) · [未设置改之前](linux-tide-rebase/native-before.png) · [未设置](linux-tide-rebase/native-after.png)

## 第三百零二步 · 浅色 Tide 的代理卡片悬停边

场景：设置打开在 Network。Follow system 仍是选中。指针停在未选中的 Manual 上，没有点击任何模式卡片。旁边的 Off 没有指针。网页未选中卡片平时是 `border-border-default`，悬停改成 `border-border-strong`，底色不变。强边取自 `tokens.css` 的 `--color-border-strong`：浅色 Tide 是 `#9aa4ae`，未设置调色板是 `#a9a9ae`。

结果：Tide 下 Manual 的边从 428 个 `#c5cdd4` 变成 428 个 `#9aa4ae`。整窗 `#c5cdd4` 从 858 降到 430，剩下的是 Off，仍是 430 个。选中卡片的边仍是 430 个 `#1a8f8a`（整窗 433），底色仍是 10098 个 `#e0edf9`。顶边 y=179 上，Manual 的 x=613–780 是 168 个 `#9aa4ae`，Off 的 x=805–973 仍是 169 个 `#c5cdd4`，选中的 x=420–588 仍是 169 个 `#1a8f8a`。未设置调色板时，Manual 的 428 个从 `#cbcbcf` 变成 `#a9a9ae`，Off 仍是 430 个 `#cbcbcf`，选中边仍是 `#0485f7`。没有写入代理设置。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-proxy-hover/tide-before.png) · [Tide](linux-tide-proxy-hover/tide-after.png) · [未设置改之前](linux-tide-proxy-hover/native-before.png) · [未设置](linux-tide-proxy-hover/native-after.png)

## 第三百零三步 · 浅色 Tide 的滚动条悬停

场景：临时写入 160 行的 `replay-scroll.txt`，侧栏点 Changes，再点这一行。指针停在滑块上，没有拖动，也没有点状态字母或 Stage All。网页滑块悬停是 `--color-border-strong`。测完删除了这个文件。

结果：滑块仍在 x=1189–1194、y=136–242。指针盖住 y=195–211，两边露出的像素是 513 个。Tide 改之前这 513 个是 `#b4bec6`，改之后全部是 `#9aa4ae`，整窗 `#b4bec6` 变成 0。未设置调色板时这 513 个从 `#b9b9bd` 变成 `#a9a9ae`，整窗 `#b9b9bd` 变成 0。`replay-scroll.txt` 已删除。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-scroll-hover/tide-before.png) · [Tide](linux-tide-scroll-hover/tide-after.png) · [未设置改之前](linux-tide-scroll-hover/native-before.png) · [未设置](linux-tide-scroll-hover/native-after.png)

## 第三百零四步 · 浅色 Tide 的贮藏行悬停

场景：只把未跟踪的 `replay-hover.txt` 放进 `stash@{0}`，消息是 tide-hover。指针停在这一行上，没有点 View、Apply、Apply & delete 或 Delete。网页未选中的列表行悬停是 `hover:bg-bg-elevated`。测完丢掉这条贮藏，文件没有回到工作区。

结果：这一行在 y=386–421，宽到 x=225。Tide 改之前这 6758 个像素是 `#e4e4e6`，整窗也只有这 6758 个。改之后全部是 `#eef1f4`，整窗 `#e4e4e6` 变成 0，抬起色从 36281 增到 43039。未设置调色板时这 6758 个从 `#e4e4e6` 变成 `#f4f4f5`，整窗 `#e4e4e6` 从 6800 剩 42，那 42 个在标题栏，改之前就在行外。抬起色同样从 36281 增到 43039。没有点开这一行，所以选中底色没有测。贮藏已删除。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-stashrow/tide-before.png) · [Tide](linux-tide-stashrow/tide-after.png) · [未设置改之前](linux-tide-stashrow/native-before.png) · [未设置](linux-tide-stashrow/native-after.png)

## 第三百零五步 · 浅色 Tide 的贮藏文件悬停

场景：把 `replay-hover-a.txt` 和 `replay-hover-b.txt` 放进 `stash@{0}`。点开这一行后，详情列出 4 个文件，第一行 `.gitmodules` 被选中。指针停在未选中的 `replay-hover-b.txt` 上。没有点 Delete、Apply & delete 或 Apply。网页未选中的贮藏文件悬停是 `hover:bg-bg-secondary`。测完丢掉这条贮藏，两个文件没有回到工作区。

结果：这一行在 y=259–290。Tide 改之前这 15499 个像素是 `#e4e4e6`，整窗也是 15499。改之后全部是 `#e6ebef`，整窗 `#e4e4e6` 变成 0，次表面从 376 增到 15875。未设置调色板时这 15499 个从 `#e4e4e6` 变成 `#dfdfdf`，整窗 `#e4e4e6` 从 15500 剩 1，那 1 个改之前就在行外。次表面从 376 增到 15876。选中的 `.gitmodules` 仍是 16250 个 `#deeced`，未设置调色板时是 16251 个 `#d5e2ef`。贮藏已删除。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-stashfile/tide-before.png) · [Tide](linux-tide-stashfile/tide-after.png) · [未设置改之前](linux-tide-stashfile/native-before.png) · [未设置](linux-tide-stashfile/native-after.png)

## 第三百零六步 · 浅色 Tide 的提交说明框

场景：侧栏点 Changes，请求点 (100, 129)。说明框没有焦点，也没有文字。没有点进框里，没有输入，也没有点 Commit。网页说明框是输入框：底色是抬起色，未聚焦边框是默认边。提交类型下拉仍是原来的 `#f1f1f2`，这一步没有改。

结果：说明框内部 y=590–698、x=241–567，共 35643 个像素。Tide 改之前是 `#f1f1f2`，改之后全部是 `#eef1f4`。未设置调色板时这 35643 个从 `#f1f1f2` 变成 `#f4f4f5`。顶边 y=562、x=241–567 是 319 个像素，Tide 从 `#f1f1f2` 变成 `#c5cdd4`，未设置调色板时变成 `#cbcbcf`。圆角上各有 2 个抗锯齿，所以比整行少 2 个。Tide 整窗的 `#f1f1f2` 从 49019 剩 3769，剩下的是类型下拉。未设置调色板时从 49020 剩 3774。没有写入提交。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-composer/tide-before.png) · [Tide](linux-tide-composer/tide-after.png) · [未设置改之前](linux-tide-composer/native-before.png) · [未设置](linux-tide-composer/native-after.png)

## 第三百零七步 · 浅色 Tide 的提交类型

场景：侧栏点 Changes，请求点 (100, 129)。类型下拉没有打开，说明框也没有焦点。没有点下拉，没有输入，也没有点 Commit。网页这个下拉是 `bg-bg-panel`，边是 `border-border-subtle`。说明框仍是上一步的抬起色和默认边。

结果：下拉里原来的 3769 个 `#f1f1f2`，Tide 改之后全部是 `#f4f6f8`，整窗 `#f1f1f2` 变成 0。未设置调色板时这 3769 个变成 `#f8f8f8`，整窗 `#f1f1f2` 从 3774 剩 13，那 13 个在圆角上。顶边 y=526、x=245–407 是 163 个像素，底边 y=553 同样是 163 个，从 `#e5e5e5` 变成 Tide `#d5dce2`、未设置时 `#dbdbdd`。左右在 y=532–547，x=239 和 x=413，共 32 个像素，也是这条分隔线。说明框内部 y=590–698 仍是 35643 个抬起色。没有写入提交。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-typeselect/tide-before.png) · [Tide](linux-tide-typeselect/tide-after.png) · [未设置改之前](linux-tide-typeselect/native-before.png) · [未设置](linux-tide-typeselect/native-after.png)

## 第三百零八步 · 浅色 Tide 的 .gitignore 编辑框

场景：侧栏点 Changes，请求点 (100, 129)，再点 Edit .gitignore，请求点 (523, 526)。指针随后移开，编辑框没有悬停，也没有焦点。没有点 Save，也没有点 Cancel。网页这个框是 HeroUI 主文本框，底色是字段底（抬起色），边是字段边（默认边）。

结果：框内 y=250–510、x=330–860 的 138591 个像素从 `#eeeeef` 变成 Tide `#eef1f4`，未设置调色板时变成 `#f4f4f5`。两边整窗 `#eeeeef` 都从 171597 变成 0。顶边 y=233、x=309–888 的 570 个像素从 `#e1e1e3` 变成 Tide `#c5cdd4`、未设置时 `#cbcbcf`。整窗旧边 `#e1e1e3` 从 1712 变成 0。没有写入 `.gitignore`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-gitignore/tide-before.png) · [Tide](linux-tide-gitignore/tide-after.png) · [未设置改之前](linux-tide-gitignore/native-before.png) · [未设置](linux-tide-gitignore/native-after.png)

## 第三百零九步 · 浅色 Tide 的已选路径条

场景：点 Repository，请求点 (180, 12)，再点 Add，请求点 (165, 116)。位置框已有焦点，键入 `/tmp/gw-chip` 后按 Enter，路径进入 Selected (1)。没有点 Add 1 repositories。指针随后移开。网页这条是 `bg-bg-secondary`。

结果：条内 y=448–452、x=390–779 的 1950 个像素从 `#eeeeef` 变成 Tide `#e6ebef`，未设置调色板时变成 `#dfdfdf`。Tide 整窗 `#eeeeef` 从 10925 变成 0。未设置时整窗从 10926 剩 1。档案仍是原来的两条仓库，没有登记 `/tmp/gw-chip`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-pathchip/tide-before.png) · [Tide](linux-tide-pathchip/tide-after.png) · [未设置改之前](linux-tide-pathchip/native-before.png) · [未设置](linux-tide-pathchip/native-after.png)

## 第三百一十步 · 浅色 Tide 的 More actions 悬停

场景：点历史里的 seed，请求点 (550, 122)，再把指针停在提交头的 More actions 上，请求点 (1133, 444)。没有点开菜单。网页这个按钮是 ghost，悬停底色是 `--default`，也就是次表面。

结果：按钮内 y=408–413、x=1083–1185 的 618 个像素从 `#ececee` 变成 Tide `#e6ebef`，未设置调色板时变成 `#dfdfdf`。Tide 整窗 `#ececee` 从 2376 变成 0。未设置时整窗 `#ececee` 从 235863 变成 233487，少掉的 2376 是整颗按钮，画布本身仍是 `#ececee`。没有点 Tag、Cherry-pick 或 Revert。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-more/tide-before.png) · [Tide](linux-tide-more/tide-after.png) · [未设置改之前](linux-tide-more/native-before.png) · [未设置](linux-tide-more/native-after.png)

## 第三百一十一步 · 浅色 Tide 的空标签按钮

场景：点历史里的 seed，请求点 (550, 122)，再点 More actions，请求点 (1133, 444)，再点 Tag，请求点 (1048, 495)。名称框是空的，没有输入。没有点 Create tag，也没有点 Close。新建分支对话框里的同一颗禁用按钮没有打开。

结果：按钮内 y=479–484、x=524–820 的 1782 个像素从 `#7cbdf6` 变成 Tide `#83c0be`，未设置调色板时变成 `#78b9ee`。Tide 整窗 `#7cbdf6` 从 8043 变成 0。未设置时整窗也从 8043 变成 0。`git tag` 仍是空的。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-tagbtn/tide-before.png) · [Tide](linux-tide-tagbtn/tide-after.png) · [未设置改之前](linux-tide-tagbtn/native-before.png) · [未设置](linux-tide-tagbtn/native-after.png)

## 第三百一十二步 · 浅色 Tide 的差异上下文行

场景：临时把 `README.md` 从一行 `seed` 改成再加一行 `extra`，让工作区差异出现一行未改动的上下文。点 Changes，请求点 (100, 129)，再点 `README.md`，请求点 (400, 200)。没有点 Stage、Stage All 或 Commit。网页上下文行没有单独的底色类，继承所在的面板。块头 `#f0f0f3` 和新增、删除行的颜色没有改。截图后执行 `git checkout -- README.md`。

结果：上下文行内 y=179–184、x=700–1099 的 2400 个像素从 `#f8f8f8` 变成 Tide `#f4f6f8`。Tide 整窗 `#f8f8f8` 从 11196 变成 0，面板色 `#f4f6f8` 从 731262 变成 742458，增加的 11196 就是原先整块上下文。未设置调色板时这一带仍是 2400 个 `#f8f8f8`，整窗计数仍是 510042，因为原来的颜色就是未设置时的面板色。`README.md` 已还原成 `seed`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-context/tide-before.png) · [Tide](linux-tide-context/tide-after.png) · [未设置改之前](linux-tide-context/native-before.png) · [未设置](linux-tide-context/native-after.png)

## 第三百一十三步 · 浅色 Tide 的拣选取消按钮

场景：在历史里右键 seed，请求点 (550, 122)，再点 Cherry-pick Commit，请求点 (640, 342)。指针停在 Cancel 上时请求点是 (445, 458)。没有点 Cherry-pick。网页这个取消按钮是 secondary：静止是次表面，悬停是抬起色。重置确认框用同一套颜色，这次没有打开。

结果：悬停时按钮内 y=420–427、x=386–503 的 944 个像素从 `#e8e8e8` 变成 Tide `#eef1f4`，未设置调色板时变成 `#f4f4f5`。Tide 整窗 `#e8e8e8` 从 3263 变成 0。未设置时从 3271 变成 0。指针移开后，同一带 944 个像素是次表面，Tide `#e6ebef`，未设置调色板时 `#dfdfdf`。Tide 下改之前、指针不在按钮上时，这一带是对话框透出的 `#eef1f4`。没有点 Cherry-pick。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 悬停改之前](linux-tide-cancel/tide-before.png) · [Tide 悬停](linux-tide-cancel/tide-after.png) · [未设置悬停改之前](linux-tide-cancel/native-before.png) · [未设置悬停](linux-tide-cancel/native-after.png) · [Tide 静止](linux-tide-cancel/tide-rest.png) · [未设置静止](linux-tide-cancel/native-rest.png)

## 第三百一十四步 · 浅色 Tide 的变基待办行

场景：用 `commit-tree` 让 `main` 暂时比 `recovery-eaeb70e` 多一个空提交 `bc652f7`，工作区和索引没有改。右键 `recovery-eaeb70e`，请求点 (120, 328)，再点 Interactive rebase，请求点 (240, 759)。没有点 Start，也没有点 Merge、Rebase 或 Delete。网页待办行是 `bg-bg-secondary`，行本身没有边。截图后把 `main` 指回 `eaeb70e`。拖拽预览用了同一色，这次没有拖。

结果：行内 y=390–394、x=300–899 的 3000 个像素从 `#f1f1f2` 变成 Tide `#e6ebef`，未设置调色板时变成 `#dfdfdf`。Tide 和未设置调色板的整窗 `#f1f1f2` 都从 18420 变成 0。没有进入 `rebase-merge`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-todo/tide-before.png) · [Tide](linux-tide-todo/tide-after.png) · [未设置改之前](linux-tide-todo/native-before.png) · [未设置](linux-tide-todo/native-after.png)

运行 46465395934 已结束，结论是失败。Ubuntu 与 Windows 任务通过。macOS 任务在 22:25 UTC 才开始，22:30 UTC 结束，失败在 Test native Clone origin and destination enforcement：编译 `gitwave-core` 测试时 `rustix::fs::mkfifoat` 不在 `rustix::fs` 里，位置是 `core/src/infrastructure/git/diff.rs:693`。这次运行没有 Windows 安装包产物。本机没有改这段测试。

## 第三百一十五步 · Apple 上的 FIFO 测试

场景：macOS 任务编译 `gitwave-core` 的测试时，`rustix::fs::mkfifoat` 不存在。rustix 1.1 把 `mkfifoat` 实现成 `mknodat`，并在 Apple 上整个不导出。失败的那一步会编译全部 core 测试，过滤词只决定跑哪些。

结果：Apple 上改为调用系统 `mkfifo`，其它 Unix 仍用 `rustix::fs::mkfifoat`。本机 Linux 上 `image_worktree_read_keeps_symlink_targets_inside_the_repository` 通过。core 的 Clippy `-D warnings` 通过。这次提交当时没有重跑 macOS 任务。提交 `affac06` 的预览任务 [46561577743](https://github.com/Yangshifu1024/GitWave/actions/runs/46561577743) 里 macOS 已通过，见第三百一十八步。

## 第三百一十六步 · 从右向左时的搜索框装饰

场景：界面语言仍是英语，进程的 `LANGUAGE` 设为 `ar_EG`，布局方向因此从右向左。点开 Search commits，请求点 (1040, 96)，输入 `seed`。没有点结果行。网页搜索框的放大镜在左侧，清除按钮在右侧。光标仍按系统方向移动，这次没有再测方向键。

结果：修改前，输入框在 x=297–900、y=344–379。清除按钮的墨迹在左侧 x=310–315，文字和放大镜在右侧 x=844–889。修改后，Tide 和未设置调色板都是放大镜 x=309–319，文字 `seed` x=331–358，清除按钮 x=884–889。从左到右时放大镜仍从 x=307 开始。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-search-rtl/tide-before.png) · [Tide](linux-search-rtl/tide-after.png) · [未设置](linux-search-rtl/native-after.png) · [从左到右](linux-search-rtl/tide-ltr.png)

## 第三百一十七步 · 浅色 Tide 的标题栏按钮悬停

场景：指针停在标题栏的 Fetch 上，请求点 (945, 8)。没有点击，所以没有发起获取。网页 `ActionBarButton` 的悬停是 `hover:bg-bg-elevated`。贮藏、拉取和推送走同一个按钮函数，这次只把指针放在 Fetch 上。

结果：按钮内 y=9–10、x=916–978 的 126 个像素从次表面变成抬起色。Tide 从 `#e6ebef` 变成 `#eef1f4`，未设置调色板时从 `#dfdfdf` 变成 `#f4f4f5`。整窗原来的次表面像素是 608，两边都变成 0。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-toolbar-hover/tide-before.png) · [Tide](linux-tide-toolbar-hover/tide-after.png) · [未设置改之前](linux-tide-toolbar-hover/native-before.png) · [未设置](linux-tide-toolbar-hover/native-after.png)

## 第三百一十八步 · Windows 预览的稳定文件判断

场景：提交 `affac06` 的预览任务 [46561577743](https://github.com/Yangshifu1024/GitWave/actions/runs/46561577743)。macOS 任务 [142350207322](https://github.com/Yangshifu1024/GitWave/actions/runs/46561577743/job/142350207322) 和 Ubuntu 任务 [142350207031](https://github.com/Yangshifu1024/GitWave/actions/runs/46561577743/job/142350207031) 通过。Windows 任务 [142350206840](https://github.com/Yangshifu1024/GitWave/actions/runs/46561577743/job/142350206840) 在 Clippy 编译 `gitwave-core` 时失败，还没跑到测试。同一提交的 push 运行 [46561568860](https://github.com/Yangshifu1024/GitWave/actions/runs/46561568860) 也是 macOS 和 Ubuntu 通过、Windows 失败。运行 46465395934 的结论没有改，那次仍然没有 Windows 安装包。

结果：失败是 `error[E0658]`，`webview_preferences.rs` 用了仍不稳定的 `volume_serial_number` 和 `file_index`。同一文件判断改走已经依赖的 `same-file`。硬链接测试 `the_export_refuses_a_path_inside_stable_data_or_a_link_to_it` 在本机 Linux 通过，稳定库文件没有被改写。`conflict.rs` 里只在 Unix 上需要的 `mut` 拆开了，否则 `-D warnings` 会在 Windows 上再停一次。本机 core 的 Clippy `-D warnings` 通过。这次提交之后的 Windows 任务还没有结果。

## 第三百一十九步 · 浅色 Tide 的历史文件树选中行

场景：点开 seed，请求点 (550, 122)，指针再移到窗口左上角。历史详情里 `README.md` 是选中的文件。没有点这个文件名，也没有点比较或 More actions。网页选中文件是强调色 10% 叠在透明上，父层是抬起色。同一套 10% 混合已经对上侧栏选中色。历史提交行仍用测得的 `#dfedf8`，没有改。选中后再悬停这次没有测。

结果：文件行（234,501）–（461,528）的 5857 个像素从 `#dcebf7` 变成 Tide `#d9e7e9`，未设置调色板时变成 `#dce9f5`。整窗原来的 `#dcebf7` 从 5857 变成 0。行外的文件栏仍是抬起色，Tide `#eef1f4`，未设置调色板时 `#f4f4f5`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-filetree/tide-before.png) · [Tide](linux-tide-filetree/tide-after.png) · [未设置改之前](linux-tide-filetree/native-before.png) · [未设置](linux-tide-filetree/native-after.png)

## 第三百二十步 · 浅色 Tide 的冲突文件选中行

场景：另建的 `/tmp/gw-merge-repo` 仍停在 `note.txt` 冲突，`MERGE_HEAD` 还在。预览档案临时把 seed 的路径指到这个仓库。点 Resolve，请求点 (1036, 63)，再点左侧 `note.txt`，请求点 (80, 190)。指针随后移开。没有点 Abort merge，没有点 Mark resolved，也没有点 Explain。截完后把档案字节恢复。回放仓库没有被改。网页这一行是 `bg-accent/10`，父层是面板。历史提交的选中色就是这一层：Tide `#deeced`，未设置调色板时 `#dfedf8`。选中后再悬停这次没有测。

结果：文件行（3,149）–（249,176）的 6672 个像素从 `#dfe7f0` 变成 Tide `#deeced`，未设置调色板时变成 `#dfedf8`。整窗原来的 `#dfe7f0` 从 6672 变成 0。行外仍是面板色，Tide `#f4f6f8`，未设置调色板时 `#f8f8f8`。`MERGE_HEAD` 还在，`note.txt` 仍是未合并。预览档案里的 seed 路径已恢复成 `/tmp/gw-wt-repo`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。忽略规则的选中卡仍是 `#dfe7f0`，这次没有打开。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-conflictrow/tide-before.png) · [Tide](linux-tide-conflictrow/tide-after.png) · [未设置改之前](linux-tide-conflictrow/native-before.png) · [未设置](linux-tide-conflictrow/native-after.png)

## 第三百二十一步 · 浅色 Tide 的逐行暂存复选框

场景：临时把 `README.md` 从一行 `seed` 改成再加一行 `extra`。点 Changes，请求点 (100, 129)，再点 `README.md`，请求点 (300, 200)，再点 Stage selected changes，请求点 (620, 136)。对话框里有两个未勾选的方框，分别对着 `seed` 和 `+extra`。没有点 Apply whole hunk，也没有点 Apply selected lines。截完后执行 `git checkout -- README.md`。网页这一处是系统复选框。预览原来把未勾选的底色写成 `#f8f8f8`，这就是未设置调色板时的面板色。边框 `#c7c7cb` 没有改。

结果：两个方框（290,421）–（310,446）的 160 个像素从 `#f8f8f8` 变成 Tide `#f4f6f8`。Tide 整窗的 `#f8f8f8` 从 162 变成 2，剩下的不在方框里。未设置调色板时这一带仍是 160 个 `#f8f8f8`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-partial/tide-before.png) · [Tide](linux-tide-partial/tide-after.png) · [未设置改之前](linux-tide-partial/native-before.png) · [未设置](linux-tide-partial/native-after.png)

## 第三百二十二步 · 浅色 Tide 的逐行暂存复选框边

场景：仍临时把 `README.md` 加上一行 `extra`，再打开 Stage selected changes。请求点仍是 Changes (100, 129)、`README.md` (300, 200)、按钮 (620, 136)。没有点 Apply whole hunk，也没有点 Apply selected lines。截完后执行 `git checkout -- README.md`。其它复选框的未选中边是默认边。这一对方框原来是 `#c7c7cb`。网页这一处是系统复选框，没有单独的边色。

结果：边（296,420）–（307,447）的 32 个像素从 `#c7c7cb` 变成 Tide `#c5cdd4`，未设置调色板时变成 `#cbcbcf`。整窗原来的 `#c7c7cb` 从 32 变成 0。方框内部仍是上一步的面板色。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-partial-border/tide-before.png) · [Tide](linux-tide-partial-border/tide-after.png) · [未设置改之前](linux-tide-partial-border/native-before.png) · [未设置](linux-tide-partial-border/native-after.png)

## 第三百二十三步 · 浅色 Tide 的克隆进度条底槽

场景：打开 Clone remote repo，地址填本机 `git://127.0.0.1/gw-clone-src`，目标填 `/tmp/gw-clone-dest`，按 Enter 开始克隆。截图时进度条还在走，没有等它结束，也没有点 Cancel。网页这条底槽是 `bg-bg-secondary`。原来写成固定的 `#e3e3e7`。填充仍是强调色。测完把预览档案恢复成原来的两个仓库，并删掉目标目录。回放仓库没有被改。

结果：底槽（412,465）–（821,470）的 2454 个像素从 `#e3e3e7` 变成 Tide `#e6ebef`。整窗原来的 `#e3e3e7` 从 2454 变成 0。未设置调色板时同一块是 2450 个 `#dfdfdf`，另外 4 个是圆角上的抗锯齿。填充仍是 216 个强调色，Tide `#1a8f8a`，未设置调色板时 `#0485f7`。预览档案仍是 `/tmp/gw-wt-repo` 和 `/tmp/gw-wt-out/linked`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-clone-track/tide-before.png) · [Tide](linux-tide-clone-track/tide-after.png) · [未设置](linux-tide-clone-track/native-after.png)

## 第三百二十四步 · Windows 预览的 FIFO 测试

场景：提交 `befc3e9` 的预览。push 运行 [46565398247](https://github.com/Yangshifu1024/GitWave/actions/runs/46565398247) 的 Windows 任务 [142363012500](https://github.com/Yangshifu1024/GitWave/actions/runs/46565398247/job/142363012500)，以及 PR 运行 [46565406292](https://github.com/Yangshifu1024/GitWave/actions/runs/46565406292) 的 Windows 任务 [142362999992](https://github.com/Yangshifu1024/GitWave/actions/runs/46565406292/job/142362999992)，都在编译 `gitwave-core` 测试时失败。两次运行里另外两个平台通过。PR 这次的 Windows Clippy 已经通过，同一文件判断不再挡住编译。运行 46465395934 仍然没有 Windows 安装包。

结果：失败是 `error[E0433]`，`diff.rs` 的 `make_fifo` 在非 Apple 上都调用 `rustix::fs::mkfifoat`。`rustix` 只写在 Unix 依赖里，Windows 编译这个函数时找不到 crate。调用它的测试本来就只在 Unix 上跑，所以这个函数也改为只在 Unix 上编译。Apple 仍走系统 `mkfifo`，其它 Unix 仍走 rustix。本机 Linux 上 `image_worktree_read_keeps_symlink_targets_inside_the_repository` 通过。这次提交之后的 Windows 任务还没有结果。

## 第三百二十五步 · 已打开的 worktree 直接切换

场景：回放仓库只有主工作树。临时用已有分支 `replay-wt` 在 `/tmp/gw-wt-replay-wt` 加一份工作树，并把预览里第二条仓库的路径指到这里。启动后标签是 seed 和 qw-wt-replay-wt，当前是 seed，分支是 main，变更数是 3。侧栏 Worktrees 已展开。点第二行的切换图标，请求点 (170, 556)。没有点删除图标。

结果：当前标签变成 qw-wt-replay-wt，分支是 replay-wt，变更数是 0。标签仍是两条，档案里的仓库行仍是两条。`workspace_history` 记的是原来的第二条 `r-18ece9fe86ad1ad7`，没有新仓库。主工作树仍是 `main`，`eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完删掉这份临时工作树，档案路径恢复成 `/tmp/gw-wt-out/linked`，选择恢复成 seed。丢失的条目会不会挡住后面的检出，这次没有在桌面点开。[切换前](linux-worktree-switch/before.png) · [切换后](linux-worktree-switch/after.png)

## 第三百二十六步 · 浅色 Tide 的逐行暂存重试按钮

场景：临时把回放仓库的 `README.md` 改成可执行，并在末尾加一行。点 Changes，请求点 (100, 129)，再点 `README.md`，请求点 (320, 200)，再点 Stage selected changes，请求点 (650, 133)。对话框只显示说明和 Retry，没有 hunk。没有点 Retry。网页这一处是默认的次要按钮，没有单独的灰底。预览原来把 Retry 涂成 `#e7e7e7`。测完执行 `git checkout -- README.md`。

结果：按钮（297,403）–（354,432）里，未设置调色板时的 1521 个 `#e7e7e7` 变成 1513 个抬起色 `#f4f4f5`。Tide 同一块的 1513 个 `#e7e7e7` 变成 1513 个抬起色 `#eef1f4`。改完后整窗还剩 1 个 `#e7e7e7`，在标题角 (23, 13)，不在按钮上。回放仓库仍是 `eaeb70e`，状态回到 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`，`README.md` 恢复成 0644。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-partial-retry/tide-before.png) · [Tide](linux-tide-partial-retry/tide-after.png) · [未设置改之前](linux-tide-partial-retry/native-before.png) · [未设置](linux-tide-partial-retry/native-after.png)

## 第三百二十七步 · 浅色 Tide 的连接失败结果

场景：`Ctrl+,` 打开 Settings，点 SSH Keys，再点测试图标。Host 换成 `127.0.0.1`，User 换成 `replay`，Tab 到 Run test 再按 Space。结果写着 Failed，下面是 `ssh: connect to host 127.0.0.1 port 22: Connection refused`。没有点 Close，也没有添加密钥。网页这一块是 `bg-danger/10`。原来涂成固定的 `#fde8e8`，Tide 下也不变。成功时的绿色 `#e5f6ea` 这次没有出现。

结果：结果块（425,353）–（968,444）里，Tide 和未设置调色板原来都是 48263 个 `#fde8e8`。改成危险色 10% 之后，这一块变成 48255 个像素：Tide `#f0dee1`，未设置调色板时 `#f5e1e2`。整窗的 `#fde8e8` 从 48263 变成 0。旁边的卡片仍是对话框抬起色，Tide `#eef1f4`，未设置调色板时 `#f4f4f5`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-ssh-fail/tide-before.png) · [Tide](linux-tide-ssh-fail/tide-after.png) · [未设置改之前](linux-tide-ssh-fail/native-before.png) · [未设置](linux-tide-ssh-fail/native-after.png)

## 第三百二十八步 · 浅色 Tide 的修订提示

场景：临时让 `main` 跟踪本地分支 `replay-wt`，这样修订确认会显示已推送提示。点 Changes，请求点 (100, 129)，再点下面的 Amend，请求点 (470, 750)。对话框标题是 Amend the most recent commit?，中间有一条提示。没有点对话框里的 Amend。Escape 关掉。测完执行 `git branch --unset-upstream`。网页这一条是 `border-warning/50` 和 `bg-warning/5`。原来底色是 `#faf2e7`，边是 `#f5ce96`，Tide 下也不变。进入修订模式后输入框的边仍是 `#f5ce96`，这次没有进入修订模式。

结果：提示（377,383）–（820,430）里，Tide 和未设置调色板原来都是 17924 个 `#faf2e7`。改成警告色 5% 之后，这一块仍是 17924 个像素：Tide `#eeedea`，未设置调色板时 `#f4f0eb`。边原来是 944 个 `#f5ce96`，改成警告色 50% 之后仍是 944 个像素：Tide `#f2c987`，未设置调色板时 `#f5cb87`。整窗这两种旧颜色都变成 0。回放仓库仍是 `eaeb70e`，不再跟踪上游，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-amend-warning/tide-before.png) · [Tide](linux-tide-amend-warning/tide-after.png) · [未设置改之前](linux-tide-amend-warning/native-before.png) · [未设置](linux-tide-amend-warning/native-after.png)

## 第三百二十九步 · 浅色 Tide 的冲突横幅

场景：另建一份克隆 `/tmp/gw-conflict`，从 `eaeb70e` 分出 `c1` 和 `c2`，两边都新增 `note.txt` 再合并，形成 add/add 冲突。预览里 `repo-replay` 的路径临时指到这份克隆。点 Changes，请求点 (100, 180)。横幅写着 Conflicts: 1，旁边是 Resolve conflicts。没有点 Resolve，也没有点 Abort merge。测完把路径改回 `/tmp/gw-wt-repo`，并删掉这份克隆。网页这一条是 `bg-warning/5` 和 `border-warning/30`。原来底色是 `#f8f4eb`，底边是 `#e9d9be`，Tide 下也不变。标题栏那条 Merge in progress 这次没有改。

结果：横幅里 Tide 原来是 33853 个 `#f8f4eb`，未设置调色板时整窗是 33855 个。改成警告色 5% 之后，这一块是 33853 个像素：Tide `#f4f1ed`，未设置调色板时 `#f7f3ed`。底边 y=169 原来是 968 个 `#e9d9be`，改成警告色 30% 之后仍是 968 个像素：Tide `#f4dab1`，未设置调色板时 `#f6dcb1`。Tide 整窗的两种旧颜色都变成 0。未设置调色板时还剩 2 个 `#f8f4eb`，在 (915, 450) 和 (803, 474)，不在横幅上。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-conflict-banner/tide-before.png) · [Tide](linux-tide-conflict-banner/tide-after.png) · [未设置改之前](linux-tide-conflict-banner/native-before.png) · [未设置](linux-tide-conflict-banner/native-after.png)

## 第三百三十步 · 浅色 Tide 的修订说明框边

场景：点 Changes，请求点 (100, 129)，再点下面的 Amend，请求点 (470, 750)。对话框里的 Amend 在 (672, 442)，请求点 (672, 468)。确认后说明变成 `seed`，按钮写成 Amend commit。再点空白差异区 (900, 400)，让说明框失焦。没有点 Amend commit。进程退出后修订状态只在内存里，下一次启动是空的。网页这一圈是 `border-warning/50`。原来未聚焦时写成固定的 `#f5ce96`，Tide 下也不变。聚焦时仍是强调色。

结果：说明框（239,562）–（569,674）的边，Tide 和未设置调色板原来都是 840 个 `#f5ce96`。改成警告色 50% 之后仍是 840 个像素：Tide `#f2cb8c`，未设置调色板时 `#f5cd8c`。整窗的 `#f5ce96` 从 840 变成 0。框内仍是抬起色，Tide `#eef1f4`，未设置调色板时 `#f4f4f5`。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-amend-border/tide-before.png) · [Tide](linux-tide-amend-border/tide-after.png) · [未设置改之前](linux-tide-amend-border/native-before.png) · [未设置](linux-tide-amend-border/native-after.png)

## 第三百三十一步 · 浅色 Tide 的钩子圆点

场景：点 Repository，请求点 (180, 12)，再点 Hooks，请求点 (160, 186)。对话框列出钩子。已安装的 `pre-commit`、`post-commit`、`post-merge`、`pre-push`、`post-checkout` 带实心圆点。没有点 Save，也没有执行脚本。`pre-commit` 的修改时间仍是测之前的。网页这一处是 `bg-success`。原来写成 `#1f7a3a`。浅色 Tide 不改成功色。

结果：圆点在 x=265–268、y=283–496。Tide 和未设置调色板原来都是 80 个 `#1f7a3a`。改成成功色之后，这两种调色板都是 80 个 `#17c964`，整窗的 `#1f7a3a` 变成 0。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-hook-dot/tide-before.png) · [Tide](linux-tide-hook-dot/tide-after.png) · [未设置改之前](linux-tide-hook-dot/native-before.png) · [未设置](linux-tide-hook-dot/native-after.png)

## 第三百三十二步 · 浅色 Tide 的拣选确认悬停

场景：在历史里右键种子提交，请求点 (400, 131)，再点 Cherry-pick Commit，请求点 (550, 352)。对话框是「Cherry-pick eaeb70e?」。指针停在蓝色确认按钮上，请求点 (672, 458)，没有点下去。网页这一处是 primary 按钮。原来悬停和按下都写成固定的 `#3592f9`，盖住了 `ui::primary` 已有的强调色悬停。

结果：按钮范围 (523, 419)–(821, 446)。Tide 和未设置调色板原来都是 7935 个 `#3592f9`。去掉这两层覆盖之后，未设置调色板是 7931 个 `#1477cb`，Tide 是 7931 个 `#157873`，整窗的 `#3592f9` 变成 0。没有点确认。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-cherry-hover/tide-before.png) · [Tide](linux-tide-cherry-hover/tide-after.png) · [未设置改之前](linux-tide-cherry-hover/native-before.png) · [未设置](linux-tide-cherry-hover/native-after.png)

## 第三百三十三步 · 浅色 Tide 的文件按钮焦点

场景：预览窗口连按四次 Tab。第四次停在工具栏 Files。网页的操作按钮没有键盘焦点底色，全局 `:focus-visible` 也不画轮廓。原来这里写成固定的 `#dbeaf7`。没有点这个按钮，所以没有打开文件管理器。

结果：焦点底在 (311, 0)–(375, 10)。Tide 和未设置调色板原来都是 625 个 `#dbeaf7`。去掉这层之后，整窗的 `#dbeaf7` 变成 0。同一块里未设置调色板是 653 个画布色 `#ececee`，Tide 是 653 个 `#f4f6f8`。两张改之后的图和改之前只差这一块。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。侧栏分支行的键盘焦点还是这只蓝色，这次没有 Tab 到。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-files-focus/tide-before.png) · [Tide](linux-tide-files-focus/tide-after.png) · [未设置改之前](linux-tide-files-focus/native-before.png) · [未设置](linux-tide-files-focus/native-after.png)

## 第三百三十四步 · 浅色 Tide 的 LOCAL 分组焦点

场景：预览窗口连按十七次 Tab。第十七次停在侧栏 LOCAL 分组。网页这个分组按钮是透明底，全局 `:focus-visible` 不画轮廓。原来这里写成固定的 `#dbeaf7`。没有按 Enter，分组没有收起。下一次 Tab 离开这一行，没有改到分支行。

结果：分组在 y=216–245、x=0–225。Tide 和未设置调色板原来都是 6462 个 `#dbeaf7`。去掉这层之后，整窗的 `#dbeaf7` 变成 0。同一块里两种调色板都有 6462 个画布色：未设置是 `#ececee`，Tide 是 `#f4f6f8`。改前改后只差这一块。下面选中的 `main` 仍是选中色。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。分支行的键盘焦点还是 `#dbeaf7`，这次没有 Tab 到。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-local-focus/tide-before.png) · [Tide](linux-tide-local-focus/tide-after.png) · [未设置改之前](linux-tide-local-focus/native-before.png) · [未设置](linux-tide-local-focus/native-after.png)

## 第三百三十五步 · 浅色 Tide 的 LFS 已安装说明

场景：点 Repository，请求点 (180, 12)，再点 LFS，请求点 (160, 168)。对话框写着 Git LFS，下面一行是 “LFS filters are wired into this repository”。网页这一处是 `text-success`。原来写成 `#1f7a3a`。浅色 Tide 不改成功色。没有点 Track，也没有改 `.gitattributes`。

结果：说明在 (399, 356)–(606, 367)。12px 文字没有整块纯色，整窗的 `#1f7a3a` 和 `#17c964` 都是 0。绿字平均色：未设置调色板从 (81, 142, 100) 变成 (102, 206, 140)，Tide 从 (80, 142, 99) 变成 (101, 206, 140)。G 不低于 180 的像素原来是 0，改后未设置是 288，Tide 是 291。改前改后只差这一行。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-lfs-note/tide-before.png) · [Tide](linux-tide-lfs-note/tide-after.png) · [未设置改之前](linux-tide-lfs-note/native-before.png) · [未设置](linux-tide-lfs-note/native-after.png)

## 第三百三十六步 · 浅色 Tide 的历史 diff 增减计数

场景：点历史里的 seed，请求点 (400, 165)。右侧 diff 工具栏是 README.md、`+1`、`-0` 和分栏图标。网页这一处是 `text-success` 和 `text-danger`。原来写成 `#16924b` 和 `#d22f48`。浅色 Tide 不改成功色和危险色。没有改提交。

结果：计数在 (1123, 476)–(1155, 484)。12px 文字没有整块纯色。加号平均色的绿：未设置和 Tide 都从 158 变成 208。减号平均色的红：未设置从 225 变成 249，Tide 从 222 变成 249。改前改后只差这一小块。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。文件列表和贮藏详情里的增减数还是旧颜色。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-diff-count/tide-before.png) · [Tide](linux-tide-diff-count/tide-after.png) · [未设置改之前](linux-tide-diff-count/native-before.png) · [未设置](linux-tide-diff-count/native-after.png)

## 第三百三十七步 · 浅色 Tide 的已暂存 A

场景：点 Changes，请求点 (100, 129)。Staged 里有 `.gitmodules` 和 `vendor/replay`，左边各有一个 A。网页这个字母是 `text-status-active`。原来写成 `#22834c`。浅色 Tide 不改成功色。没有点 Stage、Unstage 或 Commit。

结果：两行 A 的实心像素在 x=254–256，y=343 和 y=375。Tide 和未设置调色板原来都是 6 个 `#22834c`，整窗的 `#17c964` 是 0。改成成功色之后，两种调色板都是 6 个 `#17c964`，`#22834c` 变成 0。改前改后只差 (252, 337)–(259, 377)。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。未暂存的 `?`、修改的 M、删除的 D 还是旧颜色。文件名旁边的增减数这次没有出现。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-added-letter/tide-before.png) · [Tide](linux-tide-added-letter/tide-after.png) · [未设置改之前](linux-tide-added-letter/native-before.png) · [未设置](linux-tide-added-letter/native-after.png)

## 第三百三十八步 · 浅色 Tide 的新增行底色

场景：点历史里的 seed，请求点 (400, 165)。README 的新增行铺满一块绿色。网页这条底色是 `--color-diff-add-bg`，成功色 12% 混白色，算出来是 `#e3f9ec`。原来写成 `#e4f8eb`。浅色 Tide 不改成功色，混色的另一端是白色。没有点到文件或提交。

结果：这块底色在 (515, 521)–(1198, 540)。Tide 和未设置调色板原来都是 13516 个 `#e4f8eb`，`#e3f9ec` 是 0。改完之后两种调色板都是 13516 个 `#e3f9ec`，`#e4f8eb` 是 0。改前改后的像素都落在同一块里。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。删除行和词内高亮这次没有出现。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-diff-add/tide-before.png) · [Tide](linux-tide-diff-add/tide-after.png) · [未设置改之前](linux-tide-diff-add/native-before.png) · [未设置](linux-tide-diff-add/native-after.png)

## 第三百三十九步 · 共享控件改读 GPUI Kit 主题

场景：颜色原先有两套。`palette.rs` 用进程里的调色板，大约 45 个文件另外写死 `rgb(0x…)`。GPUI Kit 的 `Theme` 只改过遮罩，Tide 时再改弹出层。Kit 的输入框、对话框和按钮读的是主题，不是这些散落的色值。启动时把工作台调色板写进 `Theme::update`：画布、抬起色、文字、边、强调色、成功色、危险色、警告色、滚动条和行悬停。共享按钮、对话框、复选框、滚动条和窗口底色改从 `cx.theme()` 读取。点历史 seed，请求点 (400, 165)。没有点提交。

结果：标题栏取样仍是画布色。未设置调色板是 `#ececee`，Tide 是 `#f4f6f8`。新增行仍是 13516 个 `#e3f9ec`。和写上主题之前的同一画面相比，两种浅色都只差 830 个标题栏文字的抗锯齿像素，没有整块表面变色。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。文件状态字母、diff 词内高亮和各屏里没有主题槽的色值还写在原地。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-theme/tide-before.png) · [Tide](linux-tide-theme/tide-after.png) · [未设置改之前](linux-tide-theme/native-before.png) · [未设置](linux-tide-theme/native-after.png)

## 第三百四十步 · 浅色 Tide 的未暂存问号

场景：点 Changes，请求点 (100, 129)。未暂存的 `.gitattributes` 左边是一个 `?`。网页是 `text-text-muted`，未暂存再乘 80% 透明度。原来写成 `#737378`。弱文字未设置调色板是 `#85858b`，浅色 Tide 是 `#7a8692`。没有点这个按钮，所以文件没有被暂存。

结果：问号没有整块纯色。取样框里偏暗像素的平均色，改之前未设置是 (187, 187, 193)，Tide 是 (189, 189, 194)。改成弱文字之后，未设置是 (194, 192, 198)，Tide 是 (188, 193, 203)。Tide 的蓝通道明显高于红通道。改前改后只差 (253, 139)–(258, 147)，未设置 36 个像素，Tide 35 个。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。修改的 M、删除的 D 还是旧颜色。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-untracked-letter/tide-before.png) · [Tide](linux-tide-untracked-letter/tide-after.png) · [未设置改之前](linux-tide-untracked-letter/native-before.png) · [未设置](linux-tide-untracked-letter/native-after.png)

## 第三百四十一步 · 浅色 Tide 的变更分区标题

场景：点 Changes，请求点 (100, 129)。Unstaged (1) 和 Staged (2) 是分区标题。网页是 `text-text-secondary`。原来写成 `#535359`。次文字未设置调色板是 `#55555b`，浅色 Tide 是 `#4a5560`。没有点 Stage All 或 Unstage All。

结果：整窗的 `#535359` 原来两种调色板都是 10 个。改完之后是 0。未设置调色板的 `#55555b` 从 120 变成 130，Tide 的 `#4a5560` 从 120 变成 130。Tide 窗口里的 `#55555b` 仍是 0。改前改后落在 (243, 104)–(310, 313)，盖住两行标题。回放仓库仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。别的 `#535359` 还写在各自的文件里。深色主题没有改。GPUI 格式检查、Clippy `-D warnings` 和 84 项测试通过。[Tide 改之前](linux-tide-section-title/tide-before.png) · [Tide](linux-tide-section-title/tide-after.png) · [未设置改之前](linux-tide-section-title/native-before.png) · [未设置](linux-tide-section-title/native-after.png)

## 第三百四十二步 · 移除 worktree 后标成缺失

场景：`/tmp/gw-wt-repo` 上新建链接工作树 `/tmp/gw-f1-linked`，分支 `f1-linked`，并在预览档案里加一行 active。启动后 Worktrees 列出主工作树和这一行，右侧有垃圾桶。点垃圾桶，请求点 (202, 555)。没有点切换，没有提交。

结果：`git worktree list` 只剩主工作树，目录 `/tmp/gw-f1-linked` 消失。档案里 `r-f1-linked` 从 active 变成 missing。标签栏有两个警告点，一个在原来的 linked，一个在 `qw-f1-linked`。同一次仓库列表读取把已经不存在的 `/tmp/gw-wt-out/linked` 也写成 missing。HEAD 仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完删除了临时仓库行和 `f1-linked` 分支。GPUI 格式检查、Clippy `-D warnings` 和 85 项测试通过。[移除前](linux-worktree-missing/before.png) · [移除后](linux-worktree-missing/after.png)

## 第三百四十三步 · 重新关联写入新路径

场景：一条仓库先标成缺失，再关联到另一个已经存在的 Git 目录。同一工作区里还有一条不受影响的仓库。临时目录在测试结束时删掉。没有打开预览窗口，也没有点 Relink。

结果：`relink_repo_stores_replacement_path_and_marks_active` 通过。原来的 id 还在，路径换成新目录，状态是 Active，`missing_since` 被清掉。另一行的路径和 Active 状态不变。再列一次仓库，结果相同。界面上的 Relink 按钮这次没有点。

## 第三百四十四步 · Linux 上提交重新关联

场景：档案里 `r-18ece9fe86ad1ad7` 指向已经不存在的 `/tmp/gw-wt-out/linked`，状态是 missing。右键标签 linked，请求点 (95, 59)。菜单里点 Relink…，请求点 (160, 217)。路径框里换成 `/tmp/gw-f1-relink`，这是一个另建的空仓库。点蓝色 Relink，请求点 (635, 436)。没有切到这条仓库，也没有改 seed。

结果：对话框关掉。标签从变淡的 linked 变成 qw-f1-relink。档案里同一条 id 的路径是 `/tmp/gw-f1-relink`，状态是 active，missing_at 被清掉。当前仓库仍是 repo-replay，HEAD 仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完把这条档案行改回原来的缺失路径，并删掉临时仓库。[菜单](linux-relink-submit/menu.png) · [填好路径](linux-relink-submit/form.png) · [提交后](linux-relink-submit/after.png)

## 第三百四十五步 · SSH 测试的 Close 与 Fetch 禁用

场景：连接测试失败后点 Close，应该只关掉这一张表单。不能调用 ssh-add，也不能把已经加载的密钥清掉。没有打开窗口。Fetch 在没有仓库时禁用，同步进行中也禁用，只有仓库开着且空闲时才能点。

结果：`close_drops_a_refused_connection_without_adding_or_clearing_keys` 通过。失败结果和错误被清掉，密钥列表还在，表单回到关闭。表单本来就关着时 Close 返回 false。`fetch_is_enabled_only_while_a_repository_is_open_and_sync_is_idle` 通过，这条规则这次没有改代码。macOS 系统菜单本来就按同一条规则禁用 Fetch，并且只在仓库或同步状态变化时重建。Linux 上还没有点 SSH 的 Close，也没有在没有仓库时点开 Fetch 菜单。

## 第三百四十六步 · Linux 上关掉失败的 SSH 测试

场景：设置里打开 SSH Keys。本机 ssh-agent 没在跑。点测试图标，Host 改成 `127.0.0.1`，User 改成 `replay`，点 Run test。失败后再点 Close。没有点加号。

结果：失败条写着 Failed，下面是 `ssh: connect to host 127.0.0.1 port 22: Connection refused`。点 Close 后这张表单消失，设置对话框还在，仍停在 SSH Keys。页面回到 ssh-agent is not running，说明还在。没有出现密钥列表，也没有执行 ssh-add。HEAD 仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[失败](linux-ssh-close/failed.png) · [关掉之后](linux-ssh-close/closed.png)

## 第三百四十七步 · 没有仓库时 Fetch 禁用

场景：单独的预览档案里只有工作区 Empty，没有仓库。点 Repository，请求点 (150, 12)。再点 Fetch，请求点 (165, 139)。没有点 Init、Clone 或 Add。回放仓库 `/tmp/gw-wt-repo` 没有打开。

结果：Init、Clone、Add 的文字能到 (27, 27, 29)。Fetch 最深约 (133, 134, 141)，LFS、Hooks、New worktree 同样是浅色。点 Fetch 后菜单还在，中间仍是 No repository selected，底栏也是 No repository selected，没有弹出获取或错误框。同步进行中的禁用仍只由 `fetch_is_enabled_only_while_a_repository_is_open_and_sync_is_idle` 覆盖，这次没有把一次同步停在半截再点。[菜单](linux-fetch-disabled/menu.png) · [点 Fetch 之后](linux-fetch-disabled/after-click.png)

## 第三百四十八步 · 同步进行中时 Fetch 禁用

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。临时加上远端 `hang-replay`，地址 `http://127.0.0.1:8765/hang.git`。本机有一个接受连接但不回应的服务。先在空闲时打开 Repository。再点 Fetch，请求点 (161, 142)。底栏出现 Fetching… 后再次打开 Repository，点同一位置。没有点 Pull、Push 或 Commit。测完删掉这个远端，并停掉那个服务。

结果：空闲时 Fetch 文字最深是 (27, 27, 29)。同步中同一行变成 (133, 133, 139)，Add 和 LFS 仍是 (27, 27, 29)。再点 Fetch 后菜单没有关掉，底栏仍是一条 Fetching…，没有第二条同步。HEAD 仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。远端只剩原来的 origin。[空闲菜单](linux-fetch-busy/idle-menu.png) · [获取中](linux-fetch-busy/status.png) · [同步中的菜单](linux-fetch-busy/menu.png) · [再点 Fetch](linux-fetch-busy/after-click.png)

## 第三百四十九步 · 从分支菜单新建标签

场景：回放仓库 `/tmp/gw-wt-repo` 已打开，HEAD 是 `eaeb70e`，当时没有标签。右键侧栏 main，请求点 (80, 285)。菜单标题是 main。点 New Tag…，请求点 (140, 483)。名称框已聚焦，键入 `f1-replay-tag`，注释留空。点 Create tag，请求点 (672, 514)。没有点 Push、New Branch、Tracking、Rename 或 Delete。测完执行 `git tag -d f1-replay-tag`。

结果：对话框标题是 Tags on eaeb70e，里面写着 No tags on this commit。创建后对话框关掉，状态栏是 Tagged eaeb70e as f1-replay-tag。历史图 seed 这一行出现 f1-replay-tag，旁边是 eaeb70e。`git rev-parse f1-replay-tag` 是 `eaeb70e`，`git cat-file -t` 是 commit，所以这是轻量标签。有标签时 Tags 默认收起，点标题后侧栏列出 f1-replay-tag（eaeb70e）。删掉标签后 HEAD 仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。没有点 Push、Tracking、Rename、Merge 或 Rebase。[菜单](linux-new-tag/menu.png) · [对话框](linux-new-tag/dialog.png) · [填好名称](linux-new-tag/filled.png) · [创建之后](linux-new-tag/created.png) · [侧栏](linux-new-tag/sidebar.png)

## 第三百五十步 · 给临时分支设置跟踪

场景：在 `/tmp/gw-wt-repo` 上从 `eaeb70e` 建出本地分支 `f1-track`，HEAD 仍是 main。右键这条分支，请求点 (70, 289)。菜单标题是 f1-track。点 Tracking…，请求点 (123, 523)。下拉框打开后点 origin/main，请求点 (440, 512)，再点 Set tracking，请求点 (671, 488)。没有点 Checkout、Push、Rename、Delete、Merge 或 Rebase。测完执行 `git branch -D f1-track`。

结果：对话框标题是 Tracking — f1-track，说明是 Current upstream: No upstream。选中后框里变成 origin/main。提交后对话框关掉，状态栏是 f1-track now tracks origin/main。侧栏这条分支出现落后 1 的标记。`git branch -vv` 写着 `f1-track eaeb70e [origin/main: behind 1]`。`main` 没有上游。删掉分支后本地不再有 `branch.f1-track` 配置，分支列表回到 main、recovery-eaeb70e、replay-wt。HEAD 仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。没有点 Push、Rename、Merge 或 Rebase。[菜单](linux-branch-tracking/menu.png) · [对话框](linux-branch-tracking/dialog.png) · [列表](linux-branch-tracking/list.png) · [选中 origin/main](linux-branch-tracking/picked.png) · [设置之后](linux-branch-tracking/done.png)

## 第三百五十一步 · 重命名临时分支

场景：在 `/tmp/gw-wt-repo` 上从 `eaeb70e` 建出本地分支 `f1-rename`，HEAD 仍是 main。右键这条分支，请求点 (70, 289)。菜单标题是 f1-rename。点 Rename…，请求点 (128, 563)。名称框里已是 `f1-rename`。全选后键入 `f1-renamed`，点 Rename，请求点 (671, 460)。没有点 Checkout、Push、Delete、Merge 或 Rebase。测完执行 `git branch -D f1-renamed`。

结果：名称还是原名时 Rename 是浅色 (120, 185, 238)。改成新名字后按钮变成实心蓝。提交后对话框关掉，状态栏是 Renamed f1-rename to f1-renamed。侧栏 LOCAL 里原来的 f1-rename 变成 f1-renamed，历史图 seed 上也换成这个名字。`git branch` 不再有 `f1-rename`，`f1-renamed` 指向 `eaeb70e`。删掉之后分支回到 main、recovery-eaeb70e、replay-wt。HEAD 仍是 `eaeb70e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。没有点 Push、Merge 或 Rebase。[菜单](linux-branch-rename/menu.png) · [原名](linux-branch-rename/dialog.png) · [新名字](linux-branch-rename/filled.png) · [改名之后](linux-branch-rename/done.png)

## 第三百五十二步 · 工作区不干净时合并被挡住

场景：在 `/tmp/gw-wt-repo` 上用 `commit-tree` 从 `eaeb70e` 的树做出提交 `725d10a`，挂到本地分支 `f1-merge`。没有改索引，也没有切换分支。HEAD 仍是 main，工作区仍是 3 个未提交文件。右键 `f1-merge`，请求点 (70, 289)。点 Merge into current，请求点 (150, 692)。对话框出来后点浅色的 Merge，请求点 (671, 522)。没有点 Discard、Stash、Checkout 或 Push。测完执行 `git branch -D f1-merge`。

结果：菜单标题是 f1-merge，里面有 Merge into current。对话框标题是 Merge branch，说明是 Merge f1-merge into main，Into 是 main，选项是 Auto — fast-forward when possible。红字是 Working copy has 3 uncommitted files — commit or stash before merging。Merge 按钮是浅色，点下去对话框还在，没有开始合并。HEAD 仍是 `eaeb70e`，最近提交仍是 seed，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。删掉分支后列表回到 main、recovery-eaeb70e、replay-wt。没有点 Push 或 Rebase。[菜单](linux-branch-merge/menu.png) · [对话框](linux-branch-merge/dialog.png) · [点 Merge 之后](linux-branch-merge/clicked.png)

## 第三百五十三步 · 工作区不干净时变基被挡住

场景：在 `/tmp/gw-wt-repo` 上用 `commit-tree` 从 `eaeb70e` 的树做出提交 `014670d`，挂到本地分支 `f1-rebase`。没有改索引，也没有切换分支。HEAD 仍是 main，工作区仍是 3 个未提交文件。右键 `f1-rebase`，请求点 (70, 289)。点 Rebase current onto this，请求点 (150, 732)。没有点 Discard、Stash、Checkout、Merge 或 Push。测完执行 `git branch -D f1-rebase`。

结果：菜单标题是 f1-rebase，里面有 Rebase current onto this。点下去没有对话框。状态栏红字是 Working copy has 3 uncommitted files. Discard them, or stash, switch, and re-apply the stash on the new branch。历史图里 main 仍停在 seed，`f1-rebase` 仍单独指着 `014670d`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。删掉分支后列表回到 main、recovery-eaeb70e、replay-wt。没有点 Push 或 Interactive rebase。[菜单](linux-branch-rebase/menu.png) · [点 Rebase 之后](linux-branch-rebase/after.png)

## 第三百五十四步 · 把临时分支推到单独的远端

场景：在 `/tmp/gw-wt-repo` 上从 `eaeb70e` 建出本地分支 `f1-push`，并加上远端 `f1-sink`，地址是空的裸仓库 `/tmp/gw-f1-push-sink`。原来的 origin 还指着 `/tmp/gw-fetch-origin`。HEAD 仍是 main。右键 `f1-push`，请求点 (70, 289)。点 Push…，请求点 (140, 403)。子菜单里点 f1-sink，请求点 (280, 407)，没有点 origin。确认框出来后点 Push，请求点 (672, 438)。测完删掉 `f1-push`、远端 `f1-sink` 和那个裸仓库。

结果：两个远端时菜单写的是 Push…，子菜单先列出 f1-sink，下面才是 origin。确认框标题是 Push，正文是 Push local branch "f1-push" to "f1-sink"?。点下去对话框关掉，状态栏是 Pushed f1-push to f1-sink。裸仓库的 `refs/heads/f1-push` 是 `eaeb70e`。origin 仍是 main `1f49f4e` 和 replay-wt `eaeb70e`，没有 `f1-push`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。删掉之后远端只剩 origin，分支回到 main、recovery-eaeb70e、replay-wt。没有点 Interactive rebase。[菜单](linux-branch-push/menu.png) · [子菜单](linux-branch-push/submenu.png) · [确认](linux-branch-push/dialog.png) · [推送之后](linux-branch-push/done.png)

## 第三百五十五步 · 交互式变基在空列表和脏工作区上停住

场景：在 `/tmp/gw-wt-repo` 上用 `commit-tree` 从 `eaeb70e` 的树做出提交 `71fcf06`，挂到本地分支 `f1-irebase`。它是当前 main 的子提交。没有改索引，也没有切换分支。工作区仍是 3 个未提交文件。右键 `f1-irebase`，请求点 (70, 289)。点 Interactive rebase，请求点 (160, 760)。对话框出来后点浅色的 Start rebase，请求点 (876, 469)。没有点 Cancel 以外的确认，也没有点 Push。测完执行 `git branch -D f1-irebase`。

结果：对话框标题是 Interactive rebase onto f1-irebase。说明是 Drag to reorder. Actions: pick / reword / edit / squash / fixup / drop. Does not auto-push。红字是 Working copy has 3 uncommitted files — commit or stash before rebasing。因为 main 是这条分支的祖先，待重放的提交是空的，正文还有 Already up to date with f1-irebase。Start rebase 是浅色 (136, 194, 246)。点下去对话框还在。没有 `.git/rebase-merge` 或 `.git/rebase-apply`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。删掉分支后列表回到 main、recovery-eaeb70e、replay-wt。[菜单](linux-branch-irebase/menu.png) · [对话框](linux-branch-irebase/dialog.png) · [点 Start rebase 之后](linux-branch-irebase/clicked.png)

## 第三百五十六步 · 更新已经对齐的子模块

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。子模块 `vendor/replay` 的地址是 `file:///tmp/gw-sub-src`，`git submodule status` 是 `e0ded9d`，和索引一致。点侧栏这一行的 Update，请求点 (134, 577)。没有点 Deinit，也没有点 Add submodule。

结果：鼠标停在 Update 上时提示 git submodule update --init --recursive。状态栏是 Submodule vendor/replay updated。没有弹出凭证框，也没有切走仓库。HEAD 仍是 `eaeb70e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git submodule status` 仍是 `e0ded9d`，子模块仓库 HEAD 也还是这一提交。暂存差异仍是 `.gitmodules` 增加 3 行、`vendor/replay` 增加 1 行。[更新之前](linux-submodule-update/before.png) · [更新之后](linux-submodule-update/after.png)

## 第三百五十七步 · 用工具栏 Files 打开文件管理器

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。鼠标停在工具栏 Files 上，请求点 (343, 12)。点下去。没有点 Terminal、Editor、Stash、Fetch、Pull 或 Push。

结果：提示是 Reveal in file manager。Thunar 窗口标题是 gw-wt-repo - Thunar，地址栏是 `/tmp/gw-wt-repo/`。进程是 `/usr/bin/thunar /tmp/gw-wt-repo`，由 `xdg-open /tmp/gw-wt-repo` 拉起。默认视图不显示点开头的文件，窗口里是 vendor 和 README.md，状态栏是 1 folder、1 file。没有弹出凭证框。GitWave 仍停在这个仓库，状态栏是 main。HEAD 仍是 `eaeb70e`，最近提交仍是 seed，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。关掉 Thunar 后工作区没有变化。[提示](linux-files-toolbar/tooltip.png) · [文件管理器](linux-files-toolbar/opened.png) · [叠在仓库上](linux-files-toolbar/after.png)

## 第三百五十八步 · 查看已暂存的 .gitmodules 差异

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。侧栏 Changes 显示 3。点 Changes，请求点 (60, 138)。未暂存是 `.gitattributes`，已暂存是 `.gitmodules` 和 `vendor/replay`。点 `.gitmodules`，请求点 (300, 368)。没有点 Stage All、Unstage All 或 Unstage。

结果：`.gitmodules` 这一行被选中，Staged 标题旁多出 Unstage。右侧标题是 `.gitmodules`，标记 STAGED +3 -0。区块是 `@@ -0,0 +1,3 @@`。三行新增是 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src`，和 `git diff --cached -- .gitmodules` 一致。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。暂存统计仍是 `.gitmodules` 增加 3 行、`vendor/replay` 增加 1 行。[文件列表](linux-changes-diff/list.png) · [已暂存差异](linux-changes-diff/diff.png)

## 第三百五十九步 · 查看未暂存的空 .gitattributes

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。`.gitattributes` 是 0 字节的未跟踪文件。点 Changes，请求点 (60, 138)。再点 `.gitattributes`，请求点 (310, 172)。没有点 Stage、Stage All 或 Unstage All。

结果：这一行被选中，Unstaged 标题旁多出 Stage。右侧标题是 `.gitattributes`，标记 UNSTAGED +0 -0，下面没有新增行。文件仍是 0 字节。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。暂存统计仍是 `.gitmodules` 增加 3 行、`vendor/replay` 增加 1 行。[未暂存差异](linux-changes-attrs/diff.png)

## 第三百六十步 · 查看已暂存的子模块 gitlink

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。`vendor/replay` 在索引里是新的 gitlink，模式 160000，指向 `e0ded9d`。点 Changes，请求点 (60, 138)。再点 `vendor/replay`，请求点 (320, 400)。没有点 Unstage 或 Unstage All。

结果：这一行被选中，Staged 标题旁多出 Unstage。右侧标题是 `vendor/replay`，标记 STAGED +1 -0。区块是 `@@ -0,0 +1,1 @@`。新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`，和 `git diff --cached -- vendor/replay` 一致。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。暂存统计仍是 `.gitmodules` 增加 3 行、`vendor/replay` 增加 1 行。[gitlink 差异](linux-changes-gitlink/diff.png)

## 第三百六十一步 · 打开未暂存文件的右键菜单

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。`.gitattributes` 是 0 字节的未跟踪文件。点 Changes，请求点 (60, 138)。在这一行右键，请求点 (310, 172)。没有点菜单里的任何一项，然后按 Escape。

结果：菜单标题是 `.gitattributes`。下面两项是红色的 Discard changes… 和 Add to .gitignore…。Escape 后菜单消失，右侧回到 No file selected。文件仍列在 Unstaged，仍是 0 字节。没有新建 `.gitignore`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-file-menu/menu.png) · [关掉之后](linux-file-menu/after.png)

## 第三百六十二步 · 打开未暂存区的 More 菜单

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。未暂存只有 0 字节的 `.gitattributes`。点 Changes，请求点 (60, 138)。点 Unstaged 标题旁的 More，请求点 (522, 134)。没有点菜单里的任何一项，然后按 Escape。

结果：More 变成按下的灰色。菜单里两项都是红色：Discard All，下面是 Discard。Escape 后红字消失。`.gitattributes` 仍在，仍是 0 字节。没有新建 `.gitignore`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-discard-menu/menu.png) · [关掉之后](linux-discard-menu/after.png)

## 第三百六十三步 · 打开 .gitignore 编辑器后取消

场景：回放仓库 `/tmp/gw-wt-repo` 没有 `.gitignore`。点 Changes，请求点 (60, 138)。点文件列表下面的 Edit .gitignore，请求点 (522, 526)。没有在编辑区打字，也没有点 Save，然后按 Escape。

结果：对话框标题是 Edit .gitignore。说明是 One pattern per line, relative to the repository root。编辑区是空的。下面是 Cancel 和实心的 Save。Escape 后对话框消失，后面仍是变更页。没有新建 `.gitignore`。`.gitattributes` 仍是 0 字节。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[对话框](linux-gitignore-editor/dialog.png) · [关掉之后](linux-gitignore-editor/after.png)

## 第三百六十四步 · 打开提交类型列表后不选择

场景：回放仓库 `/tmp/gw-wt-repo` 已打开，提交说明还是空的占位符。点 Changes，请求点 (60, 138)。点 Commit type (optional)，请求点 (320, 566)。没有点列表里的类型，也没有点 Commit 或 Amend，然后按 Escape。

结果：列表向上展开。看得见的行是 Commit type (optional)、feat、fix、chore、docs、style、refactor、perf、test、build。build 是最后一行，紧挨着下拉框，ci 没有露出来。Escape 后框里仍写 Commit type (optional)，说明区仍是占位符 feat: your commit message here…。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[列表](linux-commit-type/open.png) · [关掉之后](linux-commit-type/after.png)

## 第三百六十五步 · 滚动提交类型列表看到 ci

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。点 Changes，请求点 (60, 138)。点 Commit type (optional)，请求点 (320, 566)。指针移到列表上，请求点 (340, 460)，向下滚动四次。没有点任何一行，也没有点 Commit 或 Amend，然后按 Escape。

结果：滚动后第一行是 feat，后面是 fix、chore、docs、style、refactor、perf、test、build，最后一行是 ci。指针停在 test 上，这一行是浅灰悬停。Escape 后下拉框仍写 Commit type (optional)，说明区仍是占位符 feat: your commit message here…。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[滚到 ci](linux-commit-type-scroll/scrolled.png) · [关掉之后](linux-commit-type-scroll/after.png)

## 第三百六十六步 · 把已暂存差异切成并排

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。点 Changes，请求点 (60, 138)。点已暂存的 `.gitmodules`，请求点 (300, 368)。等差异出来后，点标题右侧的并排按钮，请求点 (1175, 136)。没有点 Stage、Unstage、Commit 或 Amend。

结果：点之前是单列。区块 `@@ -0,0 +1,3 @@` 和三行新增 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src` 从左边排起。点之后左边留空，行号和同样三行新增排在右边。标题仍是 `.gitmodules`，STAGED +3 -0。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[单列](linux-diff-split/unified.png) · [并排](linux-diff-split/split.png)

## 第三百六十七步 · 再点一次，差异回到单列

场景：同一次打开里，先按上一步点开已暂存的 `.gitmodules`，请求点 (300, 368)。点并排按钮，请求点 (1175, 136)，看到左右两列。再点同一个按钮，请求点仍是 (1175, 136)。没有点 Stage、Unstage、Commit 或 Amend。

结果：第二次点下去之后，三行新增又从左边排起。绿色文字的起点和点之前一样，都在 x=785；并排时起点在 x=1093。标题仍是 `.gitmodules`，STAGED +3 -0。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[点之前](linux-diff-unified/before.png) · [并排](linux-diff-unified/split.png) · [回到单列](linux-diff-unified/unified.png)

## 第三百六十八步 · 聚焦差异后再恢复布局

场景：回放仓库 `/tmp/gw-wt-repo` 已打开。点 Changes，请求点 (60, 138)。文件列表还在。点右上角 Focus diff，请求点 (1147, 96)。再点变成的 Restore layout，请求点 (1134, 96)。没有点 Stage、Unstage、Commit 或 Amend。

结果：点 Focus diff 后，Unstaged 和 Staged 都收起，内容区只剩 No file selected，按钮写成 Restore layout。点 Restore layout 后，未暂存的 `.gitattributes` 和已暂存的 `.gitmodules`、`vendor/replay` 都回来了，按钮变回 Focus diff。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[收起之前](linux-focus-diff/before.png) · [只剩差异](linux-focus-diff/focused.png) · [恢复之后](linux-focus-diff/restored.png)

## 第三百六十九步 · 打开提交搜索后不输入

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。历史里有 fetch-replay 和 seed。点右上角 Search commits，请求点 (1051, 95)。没有打字，也没有点搜索结果，然后按 Escape。

结果：对话框标题是 Search commits。输入框已聚焦，占位符是 Commit message, author or SHA。Escape 后对话框消失，后面仍是 History，图里还是 fetch-replay 和 seed。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[搜索框](linux-commit-search/dialog.png) · [关掉之后](linux-commit-search/after.png)

## 第三百七十步 · 用 seed 搜索提交后不点开

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)。输入框聚焦后键入 seed。没有点结果行，然后按 Escape。

结果：输入框里是 seed。下面一行是 `eaeb70e seed`，再下面是 Searched 2 of 2 commits。背后的历史图仍是 fetch-replay 和 seed，详情仍是 No commit selected。Escape 后对话框消失。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[匹配](linux-commit-search-seed/match.png) · [关掉之后](linux-commit-search-seed/after.png)

## 第三百七十一步 · 从搜索结果定位到 seed

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed。点结果行 `eaeb70e seed`，请求点 (350, 429)。没有点 More actions，也没有检出。

结果：对话框关掉。历史图里 seed 这一行被选中。详情标题是 seed，短哈希 eaeb70e。变更文件是 README.md，差异是一行新增 seed。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[定位之后](linux-commit-locate/located.png)

## 第三百七十二步 · 查看 README.md 的路径历史

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。详情里 README.md 已选中。点 Path history，请求点 (600, 418)。没有点结果行，也没有点 More actions，然后按 Escape。

结果：对话框标题是 Path history。说明是 Exact path along first parents from this commit. Earlier names are separate. README.md。下面一行是 eaeb70e seed。Escape 后对话框消失，背后仍是 seed 的详情。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[路径历史](linux-path-history/dialog.png) · [关掉之后](linux-path-history/after.png)

## 第三百七十三步 · 把 seed 记成比较基准

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点 Use as comparison base，请求点 (301, 418)。再点历史图里的 fetch-replay，请求点 (301, 132)。点 Compare to selected commit eaeb70e，请求点 (491, 418)。没有点 More actions，然后按 Escape。

结果：记下基准后，按钮文字变成 Compare to selected commit eaeb70e，详情仍是 seed。点到 fetch-replay 后，详情标题换成 fetch-replay，短哈希 1f49f4e，变更文件是 0，按钮文字仍带着 eaeb70e。对话框标题是 Compare to selected commit。正文是 eaeb70e3c524 → 1f49f4e7fa2f，以及 No file changes in this commit。`git` 里这两个提交的树都是 `2d2805be`。Escape 后对话框消失。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[记下基准](linux-compare-base/base.png) · [选中另一条](linux-compare-base/other.png) · [比较对话框](linux-compare-base/dialog.png) · [关掉之后](linux-compare-base/after.png)

## 第三百七十四步 · 取消不干净工作区的检出

场景：回放仓库 `/tmp/gw-wt-repo` 停在 main，工作区有 3 个未提交文件。右键侧栏 recovery-eaeb70e，请求点 (93, 328)。点 Checkout，请求点 (149, 363)。点 Cancel，请求点 (442, 458)。没有点 Discard，也没有点 Stash & switch。

结果：菜单标题是 recovery-eaeb70e，第一项是 Checkout。对话框标题是 Switch to recovery-eaeb70e?。说明是 Working copy has 3 uncommitted files. Discard them, or stash, switch, and re-apply the stash on the new branch.。按钮是 Cancel、红色 Discard 和蓝色 Stash & switch。点 Cancel 后对话框消失。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，当前分支仍是 main，最近提交仍是 seed。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 为空。[菜单](linux-checkout-cancel/menu.png) · [询问框](linux-checkout-cancel/dialog.png) · [取消之后](linux-checkout-cancel/after.png)

## 第三百七十五步 · 把恢复范围切到当前分支

场景：回放仓库 `/tmp/gw-wt-repo` 停在 main。点侧栏 Recovery，请求点 (40, 683)。范围先是 HEAD。再点 main，请求点 (77, 664)。没有点列表里的行，没有点硬重置，也没有点 AI explain。

结果：HEAD 被选中时列表有三条。前两条动作是 Operation，最后一条是 Initial commit。`git reflog` 里对应的是两条没有说明的记录，以及 commit (initial): seed。点 main 后，选中底色从 HEAD 换到 main。列表仍是这三条，`git reflog show main` 和 `git reflog show HEAD` 内容相同。没有打开重置确认。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，当前分支仍是 main。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[HEAD 范围](linux-recovery-scope/head.png) · [main 范围](linux-recovery-scope/main.png)

## 第三百七十六步 · 取消恢复记录上的硬重置

场景：回放仓库 `/tmp/gw-wt-repo` 停在 main。点侧栏 Recovery，请求点 (40, 683)。点第一条 Operation，请求点 (50, 694)。点 Reset branch here，请求点 (68, 757)。点 Cancel，请求点 (605, 462)。没有点红色的 Reset — discard changes，也没有点 Recovery branch 或 AI explain。

结果：详情显示 Operation，下面是 Recovery branch、Reset branch here 和 AI explain。对话框标题是 Reset "main" to eaeb70e?。说明是 Hard reset: the branch moves and uncommitted changes are discarded. This cannot be undone automatically — the reflog keeps a record.。点 Cancel 后对话框消失，第一条仍选中。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，当前分支仍是 main。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[选中记录](linux-recovery-reset/row.png) · [重置确认](linux-recovery-reset/dialog.png) · [取消之后](linux-recovery-reset/after.png)

## 第三百七十七步 · 展开仓库健康

场景：回放仓库 `/tmp/gw-wt-repo` 停在 main。点侧栏 Repo health，请求点 (70, 186)。没有点展开后的任何一行。

结果：摘要是 3 changed。展开后六行是 Unpushed no upstream、Conflict residue None、Dirty files 3、Stale branches none (30 days)、Large files none (>1 MB)、Branches / tags 3 / 0。`git status` 是 3 个未提交文件，`git branch` 是 3 条，`git tag` 为空，main 没有上游。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，当前分支仍是 main。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[展开之后](linux-repo-health/open.png)

## 第三百七十八步 · 取消工具栏拉取

场景：回放仓库 `/tmp/gw-wt-repo` 停在 main，main 没有上游。点工具栏 Pull，请求点 (1013, 12)。点 Cancel，请求点 (446, 556)。没有勾选 Rebase instead of merge 或 Stash and reapply local changes，也没有点蓝色 Pull。

结果：对话框标题是 Pull。说明是 Pull remote branches and merge them into your local branch。Remote 是 origin，Branch 是 origin/main，Into 是 main。两个选项都没勾。点 Cancel 后对话框消失。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，当前分支仍是 main。origin 仍是 `1f49f4e refs/heads/main` 和 `eaeb70e refs/heads/replay-wt`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[拉取确认](linux-pull-dialog/dialog.png) · [取消之后](linux-pull-dialog/after.png)

## 第三百七十九步 · 取消工具栏推送

场景：回放仓库 `/tmp/gw-wt-repo` 停在 main，main 没有上游。点工具栏 Push，请求点 (1126, 12)。点 Cancel，请求点 (446, 548)。没有勾选 Push tags on this commit 或 Force push，也没有点蓝色 Push。

结果：对话框标题是 Push。说明是 Push your local changes to remote repository。Remote 是 origin，Branch 是 main，To 是 origin/main。Push tags on this commit 是浅色且没勾，Force push 没勾。点 Cancel 后对话框消失。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是 `eaeb70e`，当前分支仍是 main。origin 仍是 `1f49f4e refs/heads/main` 和 `eaeb70e refs/heads/replay-wt`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[推送确认](linux-push-dialog/dialog.png) · [取消之后](linux-push-dialog/after.png)

## 第三百八十步 · 取消修订最近一次提交

场景：回放仓库 `/tmp/gw-wt-repo` 停在 main，main 没有上游。点 Changes，请求点 (60, 138)。点 Amend，请求点 (466, 750)。点 Cancel，请求点 (446, 468)。没有点蓝色 Amend，也没有点 Commit。

结果：对话框标题是 Amend the most recent commit?。说明是 This rewrites history: staged changes and the edited message will replace your last commit. The previous commit stays recoverable from the Reflog.。没有出现已推送的警告。点 Cancel 后对话框消失，说明框仍是 feat: your commit message here…，按钮仍是 Commit。`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[修订确认](linux-amend-cancel/dialog.png) · [取消之后](linux-amend-cancel/after.png)

## 第三百八十一步 · 展开 seed 的提交说明

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点标题 seed，请求点 (270, 441)。没有点 More actions。

结果：点之前标题左边是向右的箭头。点之后变成向下。`git log -1` 的说明是 seed，后面只有一个空行，所以没有多出正文。详情仍是 README.md 的一行新增 seed。侧栏 main 仍标着 HEAD。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[收起](linux-commit-message/collapsed.png) · [展开](linux-commit-message/expanded.png)

## 第三百八十二步 · 打开提交的更多操作后关掉

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点 More actions，请求点 (1126, 446)。没有点菜单里的项，然后按 Escape。

结果：菜单三项是 Tag、Cherry-pick、Revert。Escape 后菜单消失，详情仍是 seed，变更文件仍是 README.md。侧栏 main 仍标着 HEAD。`git log -1` 仍是 `eaeb70e seed`。`git tag` 为空。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-more-actions/menu.png) · [关掉之后](linux-more-actions/after.png)

## 第三百八十三步 · 取消 seed 的拣选确认

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，工作区仍有未提交改动。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点 More actions，请求点 (1126, 446)，再点 Cherry-pick，请求点 (1070, 532)。点灰色 Cancel，请求点 (448, 458)。没有点蓝色 Cherry-pick。

结果：确认标题是 Cherry-pick eaeb70e?。说明是 Applies "seed" onto the current branch as a new commit (original author preserved). The working copy must be clean.。点 Cancel 后对话框消失，详情仍是 seed。侧栏 main 仍标着 HEAD。`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[拣选确认](linux-cherry-pick-cancel/dialog.png) · [取消之后](linux-cherry-pick-cancel/after.png)

## 第三百八十四步 · 取消 seed 的还原确认

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，工作区仍有未提交改动。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点 More actions，请求点 (1126, 446)，再点 Revert，请求点 (1055, 571)。点灰色 Cancel，请求点 (448, 458)。没有点红色 Revert。

结果：确认标题是 Revert eaeb70e?。说明是 Creates a commit that undoes "seed" on the current branch. The working copy must be clean.。点 Cancel 后对话框消失，详情仍是 seed。侧栏 main 仍标着 HEAD。`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[还原确认](linux-revert-cancel/dialog.png) · [取消之后](linux-revert-cancel/after.png)

## 第三百八十五步 · 在历史里专注差异再恢复

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点 Focus diff，请求点 (1147, 96)。再点变成的 Restore layout，请求点 (1143, 97)。没有点 More actions。

结果：点 Focus diff 后，提交图和左侧变更文件列表都收起，内容区只剩 README.md 的差异，新增行仍是 seed，按钮写成 Restore layout。点 Restore layout 后，fetch-replay 和 seed 两条提交回来，变更文件列表里的 README.md 也回来，按钮变回 Focus diff。侧栏 main 仍标着 HEAD。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[专注之前](linux-history-focus/before.png) · [只剩差异](linux-history-focus/focused.png) · [恢复之后](linux-history-focus/restored.png)

## 第三百八十六步 · 当前 HEAD 的检出项是浅色

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上的 seed，请求点 (275, 159)。没有点菜单里的项，然后按 Escape。

结果：菜单列出 New Branch…、New Tag…、Checkout Commit、Reset 'main' to Here…、Cherry-pick Commit…、Revert Commit…、Copy Commit SHA、Copy Commit Info。Checkout Commit 的文字最浅，其余项是深色。Escape 后菜单消失，seed 仍选中，侧栏 main 仍标着 HEAD。`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[行菜单](linux-head-checkout-disabled/menu.png) · [关掉之后](linux-head-checkout-disabled/after.png)

## 第三百八十七步 · 另一条提交的检出项是深色

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键上面的 fetch-replay，请求点 (290, 131)。没有点菜单里的项，然后按 Escape。

结果：菜单同样列出 New Branch…、New Tag…、Checkout Commit、Reset 'main' to Here…、Cherry-pick Commit…、Revert Commit…、Copy Commit SHA、Copy Commit Info。Checkout Commit 和其他项一样是深色。Escape 后菜单消失。详情改成 fetch-replay，短哈希 1f49f4e，变更文件是 0。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`origin/main` 是 `1f49f4e fetch-replay`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[行菜单](linux-other-checkout-enabled/menu.png) · [关掉之后](linux-other-checkout-enabled/after.png)

## 第三百八十八步 · 当前 HEAD 的检出提示

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上的 seed，请求点 (275, 159)。指针移到浅色的 Checkout Commit 上，请求点 (370, 287)，没有点击。然后按 Escape。

结果：提示写成 Already the current HEAD。Escape 后菜单和提示都消失，详情仍是 seed，变更文件仍是 README.md。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[提示](linux-head-checkout-hint/hint.png) · [关掉之后](linux-head-checkout-hint/after.png)

## 第三百八十九步 · 复制 seed 的完整提交号

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上的 seed，请求点 (275, 159)，再点 Copy Commit SHA，请求点 (360, 471)。没有点 Reset，也没有点 Checkout。

结果：菜单关掉，状态栏写成 Copied to clipboard。X11 剪贴板读出 `eaeb70e3c5248fdd876fa3b3c60d60080ecad717`，和 `git rev-parse HEAD` 相同。详情仍是 seed，变更文件仍是 README.md。侧栏 main 仍标着 HEAD。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[已复制](linux-copy-sha/copied.png)

## 第三百九十步 · 复制 seed 的提交说明

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上的 seed，请求点 (275, 159)，再点 Copy Commit Info，请求点 (360, 511)。没有点 Reset，也没有点 Checkout。

结果：菜单关掉，状态栏写成 Copied to clipboard。X11 剪贴板是五行：`eaeb70e3c5248fdd876fa3b3c60d60080ecad717`、`Author: Replay`、`Date: 11/30/2026, 6:56:46 PM`、空行、`seed`。主题后面没有换行。提交时间 `2026-11-30T18:56:46+00:00` 对上这个日期。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse HEAD` 仍是这个提交号。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[已复制](linux-copy-info/copied.png)

## 第三百九十一步 · 从 seed 打开新建分支后取消

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上的 seed，请求点 (275, 159)，再点 New Branch…，请求点 (345, 192)。没有输入名字，也没有点 Create。然后按 Escape。

结果：标题是 New branch from "eaeb70e"。说明是 Creates a local branch at this tip; the current branch stays checked out.。名称框是空的，占位符是 feature/my-branch，边框是蓝色。名称为空时 Create 是浅色。Escape 后对话框消失，详情仍是 seed。侧栏 main 仍标着 HEAD。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[新建分支](linux-history-new-branch/dialog.png) · [取消之后](linux-history-new-branch/after.png)

## 第三百九十二步 · 从 seed 打开新建标签后取消

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上的 seed，请求点 (275, 159)，再点 New Tag…，请求点 (330, 232)。没有输入名字，也没有点 Create tag。然后按 Escape。

结果：标题是 Tags on eaeb70e。里面写着 No tags on this commit.。名称框是空的，占位符是 tag name (e.g. v1.2.0)，边框是蓝色。注释框占位符是 Annotation (optional — leave empty for a lightweight tag)。名称为空时 Create tag 是浅色。Escape 后对话框消失，详情仍是 seed。侧栏 main 仍标着 HEAD，侧栏 Tags 仍是 No tags yet。`git tag` 为空。`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[新建标签](linux-history-new-tag/dialog.png) · [取消之后](linux-history-new-tag/after.png)

## 第三百九十三步 · 取消把 main 重置到 seed

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，工作区仍有未提交改动。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上的 seed，请求点 (275, 159)，再点 Reset 'main' to Here…，请求点 (371, 325)。点灰色 Cancel，请求点 (448, 468)。没有点红色 Reset — discard changes。

结果：确认标题是 Reset "main" to eaeb70e?。说明是 Hard reset: the branch moves and uncommitted changes are discarded. This cannot be undone automatically — the reflog keeps a record.。点 Cancel 后对话框消失，详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main。`git log -1` 仍是 `eaeb70e seed`。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[重置确认](linux-history-reset-cancel/dialog.png) · [取消之后](linux-history-reset-cancel/after.png)

## 第三百九十四步 · 取消检出 fetch-replay

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，工作区仍有未提交改动。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键上面的 fetch-replay，请求点 (290, 131)，再点 Checkout Commit，请求点 (373, 257)。点 Cancel，请求点 (440, 459)。没有点红色 Discard，也没有点蓝色 Stash & switch。

结果：确认标题是 Switch to 1f49f4e?。说明是 Working copy has 3 uncommitted files. Discard them, or stash, switch, and re-apply the stash on the new branch.。点 Cancel 后对话框消失。详情停在 fetch-replay，变更文件是 0。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git stash list` 为空。`.gitmodules` 仍是 80 字节，`.gitattributes` 仍是 0 字节。`git reflog show HEAD` 仍是 3 条。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[检出确认](linux-history-checkout-cancel/dialog.png) · [取消之后](linux-history-checkout-cancel/after.png)

## 第三百九十五步 · 打开 origin/main 的标记菜单后关掉

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上 fetch-replay 这一行的 origin/main 标记，请求点 (890, 131)。没有点菜单里的项，然后按 Escape。

结果：菜单标题是 origin/main。下面是 Checkout、红色的 Delete Remote Br…、Copy Branch Name。红色一项在菜单宽度里被截断，完整文案是 Delete Remote Branch。Escape 后菜单消失，图上 origin/main 还在。详情停在 fetch-replay。侧栏 main 仍标着 HEAD。`git rev-parse --short=7 origin/main` 仍是 `1f49f4e`。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[标记菜单](linux-remote-ref-menu/menu.png) · [关掉之后](linux-remote-ref-menu/after.png)

## 第三百九十六步 · 复制 origin/main 的分支名

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上 fetch-replay 这一行的 origin/main 标记，请求点 (890, 131)，再点 Copy Branch Name，请求点 (977, 291)。没有点 Checkout，也没有点红色删除。

结果：菜单关掉，状态栏写成 Copied to clipboard。X11 剪贴板是 `origin/main`。图上 origin/main 还在。详情停在 fetch-replay。侧栏 main 仍标着 HEAD。`git rev-parse --short=7 origin/main` 仍是 `1f49f4e`。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[已复制](linux-copy-branch-name/copied.png)

## 第三百九十七步 · 打开当前分支标记的菜单后关掉

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上 seed 这一行的 main 标记，请求点 (883, 159)。没有点菜单里的项，然后按 Escape。

结果：菜单标题是 main。下面是 Checkout、Merge into current、红色 Delete、Copy Branch Name。前三项是浅色，Copy Branch Name 是深色。Escape 后菜单消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[标记菜单](linux-local-ref-menu/menu.png) · [关掉之后](linux-local-ref-menu/after.png)

## 第三百九十八步 · 当前分支的检出提示

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上 seed 这一行的 main 标记，请求点 (883, 159)。指针移到浅色的 Checkout 上，请求点 (940, 239)，没有点击。然后按 Escape。

结果：提示只有 current 一个词。Escape 后菜单和提示都消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[提示](linux-local-checkout-hint/hint.png) · [关掉之后](linux-local-checkout-hint/after.png)

## 第三百九十九步 · 当前分支的合并提示

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上 seed 这一行的 main 标记，请求点 (883, 159)。指针移到浅色的 Merge into current 上，请求点 (968, 279)，没有点击。然后按 Escape。

结果：提示是 Already the current branch。Escape 后菜单和提示都消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[提示](linux-local-merge-hint/hint.png) · [关掉之后](linux-local-merge-hint/after.png)

## 第四百步 · 当前分支的删除提示

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上 seed 这一行的 main 标记，请求点 (883, 159)。指针移到浅色的 Delete 上，请求点 (930, 317)，没有点击。然后按 Escape。

结果：提示是 Cannot delete the current branch。Escape 后菜单和提示都消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[提示](linux-local-delete-hint/hint.png) · [关掉之后](linux-local-delete-hint/after.png)

## 第四百零一步 · 复制当前分支的名字

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。右键图上 seed 这一行的 main 标记，请求点 (883, 159)。点 Copy Branch Name，请求点 (970, 357)。

结果：`xclip -selection clipboard -o` 只有 `main`。底栏出现 Copied to clipboard。菜单随后消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-local-copy-name/menu.png) · [复制之后](linux-local-copy-name/after.png)

## 第四百零二步 · 打开 seed 的全部引用

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点图上 seed 这一行 main 标记右边的 +2，请求点 (918, 160)。然后按 Escape。

结果：对话框标题是 All refs (3)，里面是 main、recovery-eaeb70e、replay-wt。指针还停在 +2 上，旁边也列出同样三个名字。origin/replay-wt 仍在提交详情条上，不在这个对话框里。Escape 后对话框和旁边的名单都消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[对话框](linux-all-refs/dialog.png) · [关掉之后](linux-all-refs/after.png)

## 第四百零三步 · 打开 recovery-eaeb70e 的菜单

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点图上 seed 这一行 main 标记右边的 +2，请求点 (918, 160)。右键对话框里的 recovery-eaeb70e，请求点 (435, 423)，没有点菜单项。然后按 Escape。

结果：对话框让开，菜单标题是 recovery-eaeb70e。Checkout 和 Merge into current 是深色，Delete 是红色。Escape 后菜单消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-recovery-menu/menu.png) · [关掉之后](linux-recovery-menu/after.png)

## 第四百零四步 · 打开 replay-wt 的菜单

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点图上 seed 这一行 main 标记右边的 +2，请求点 (918, 160)。右键对话框里的 replay-wt，请求点 (415, 446)，没有点菜单项。然后按 Escape。

结果：对话框让开，菜单标题是 replay-wt。Checkout 和 Merge into current 是深色，Delete 是红色。Escape 后菜单消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-replay-menu/menu.png) · [关掉之后](linux-replay-menu/after.png)

## 第四百零五步 · 复制 replay-wt 的名字

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。点图上 seed 这一行 main 标记右边的 +2，请求点 (918, 160)。右键对话框里的 replay-wt，请求点 (415, 446)。点 Copy Branch Name，请求点 (500, 644)。

结果：`xclip -selection clipboard -o` 只有 `replay-wt`。底栏出现 Copied to clipboard。菜单随后消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-replay-copy-name/menu.png) · [复制之后](linux-replay-copy-name/after.png)

## 第四百零六步 · 详情条上的 origin/replay-wt

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 Search commits，请求点 (1051, 95)，键入 seed，点结果行，请求点 (350, 429)。指针停在提交详情条的 origin/replay-wt 上，请求点 (765, 471)。再右键同一点。然后按 Escape。

结果：悬停提示是 origin/replay-wt。右键没有打开菜单，提示也消失。详情仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git branch` 仍是 main、recovery-eaeb70e、replay-wt。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[悬停](linux-origin-detail/hover.png) · [右键之后](linux-origin-detail/click.png)

## 第四百零七步 · 空闲仓库的获取项

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Repository，请求点 (169, 27)，没有点菜单项。然后按 Escape。

结果：菜单里 Init、Clone、Add、Fetch、LFS、Hooks、New worktree 都是深色。Escape 后菜单消失。没有执行获取。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-repo-fetch/menu.png) · [关掉之后](linux-repo-fetch/after.png)

## 第四百零八步 · 停在空闲的获取项上

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Repository，请求点 (169, 27)。指针停在 Fetch 上，请求点 (161, 140)，没有点击。然后按 Escape。

结果：Fetch 这一行变灰，旁边没有提示。Escape 后菜单消失。没有执行获取。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[停在上面](linux-fetch-hover/hover.png) · [关掉之后](linux-fetch-hover/after.png)

## 第四百零九步 · 停在工具栏的获取按钮上

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。指针停在窗口右上角工具栏的 Fetch 上，请求点 (954, 27)，没有点击。然后把指针移开。

结果：按钮变成白色，没有提示。指针移开后按钮恢复。没有执行获取。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[停在上面](linux-toolbar-fetch/hover.png) · [移开之后](linux-toolbar-fetch/after.png)

## 第四百一十步 · 停在工具栏的拉取按钮上

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。指针停在窗口右上角工具栏的 Pull 上，请求点 (1021, 27)，没有点击。然后把指针移开。

结果：按钮变成白色，没有提示。指针移开后按钮恢复。没有执行拉取。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[停在上面](linux-toolbar-pull/hover.png) · [移开之后](linux-toolbar-pull/after.png)

## 第四百一十一步 · 停在工具栏的推送按钮上

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。指针停在窗口右上角工具栏的 Push 上，请求点 (1126, 27)，没有点击。然后把指针移开。

结果：按钮变成白色，没有提示。指针移开后按钮恢复。没有执行推送。`origin/main` 仍是 `1f49f4e`。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[停在上面](linux-toolbar-push/hover.png) · [移开之后](linux-toolbar-push/after.png)

## 第四百一十二步 · 停在工具栏的贮藏按钮上

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。指针停在窗口右上角工具栏的 Stash 上，请求点 (866, 27)，没有点击。然后把指针移开。

结果：按钮变成白色，没有提示。指针移开后按钮恢复。没有执行贮藏。`git stash list` 仍是空的。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[停在上面](linux-toolbar-stash/hover.png) · [移开之后](linux-toolbar-stash/after.png)

## 第四百一十三步 · 点开外部终端

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Terminal，请求点 (427, 27)。然后按 Escape。

结果：没有下拉菜单。xfce4-terminal 打开，标题是 Terminal，提示符停在 `/tmp/gw-wt-repo`。标准错误里有：Failed to connect to session manager: SESSION_MANAGER environment variable not defined。没有在终端里输入命令。Escape 后窗口还在。预览进程结束后，`pgrep xfce4-terminal` 没有结果。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[打开](linux-terminal-launch/open.png) · [Escape 之后](linux-terminal-launch/after-escape.png)

## 第四百一十四步 · 打开编辑器菜单

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Editor，请求点 (534, 27)。然后按 Escape。

结果：菜单只有一行 No supported editor detected。`/usr/bin/mousepad` 存在，菜单里没有它。没有启动编辑器。`pgrep` 找不到 code、codium、zed 或 mousepad。Escape 后菜单消失。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-editor-menu/menu.png) · [关掉之后](linux-editor-menu/after.png)

## 第四百一十五步 · 在文件管理器里显示仓库

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Files，请求点 (353, 27)。然后关掉打开的文件管理器窗口，没有在里面改文件。

结果：按钮提示是 Reveal in file manager。Thunar 打开，标题是 `gw-wt-repo - Thunar`，地址栏是 `/tmp/gw-wt-repo/`，里面是 `vendor` 和 `README.md`。关掉窗口后 `pgrep` 找不到 thunar 或 xdg-open。同一张图里，上次打开过的终端按钮现在写成 Xfce Terminal。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[打开](linux-reveal-files/open.png) · [关掉之后](linux-reveal-files/after.png)

## 第四百一十六步 · 终端菜单标着当前项

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Xfce Terminal 右边的小箭头，请求点 (503, 27)，没有点菜单项。然后按 Escape。

结果：菜单写着 Xfce Terminal，旁边标着 Current。Escape 后菜单消失。没有再打开终端。`pgrep xfce4-terminal` 没有结果。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-terminal-current/menu.png) · [关掉之后](linux-terminal-current/after.png)

## 第四百一十七步 · 打开工作区列表

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Replay 右边的小箭头，请求点 (305, 27)，没有点菜单项。然后按 Escape。

结果：菜单标题是 Workspaces，下面是打了勾的 Replay。Escape 后菜单消失。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-replay-menu/menu.png) · [关掉之后](linux-replay-menu/after.png)

## 第四百一十八步 · 打开工作区菜单

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 Workspace，请求点 (87, 27)，没有点菜单项。然后按 Escape。

结果：菜单是 New、Rename、Export、Import、Delete，五项都是深色。Escape 后菜单消失。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-workspace-menu/menu.png) · [关掉之后](linux-workspace-menu/after.png)

## 第四百一十九步 · 打开文件菜单

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 File，请求点 (28, 27)，没有点菜单项。然后按 Escape。

结果：菜单是 Settings，旁边写着 Ctrl+,，然后是 About、Check for Updates、Exit。Escape 后菜单消失，窗口还在。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-file-menu/menu.png) · [关掉之后](linux-file-menu/after.png)

## 第四百二十步 · 打开关于对话框

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 File，请求点 (28, 27)。点 About，请求点 (49, 86)。没有点 App Data 或 GitHub。然后按 Escape。

结果：对话框标题是 About GitWave。下面是 GitWave、v0.12.2、Local-first Git client with AI collaboration.，以及 App Data 和 GitHub。`src-tauri/Cargo.toml` 的 version 是 0.12.2。Escape 后对话框消失，窗口还在。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[对话框](linux-about/dialog.png) · [关掉之后](linux-about/after.png)

## 第四百二十一步 · 打开应用数据目录

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 File，请求点 (28, 27)。点 About，请求点 (49, 86)。点 App Data，请求点 (580, 518)。没有点 GitHub。然后关掉文件管理器，没有在里面改文件。

结果：Thunar 标题是 `GitWave-GPUI-Preview - Thunar`，地址栏是 `/tmp/gw-wt-home/.local/share/GitWave-GPUI-Preview/`，里面是 `state.db`、`state.db-shm`、`state.db-wal`。关掉 Thunar 后关于对话框还在。没有打开浏览器。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[打开](linux-app-data/open.png) · [关掉文件管理器](linux-app-data/after.png)

## 第四百二十二步 · 从关于对话框打开 GitHub

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 File，请求点 (28, 27)。点 About，请求点 (49, 86)。点 GitHub，请求点 (645, 518)。没有点 Accept，没有登录。然后关掉浏览器。

结果：`xdg-open` 和 `google-chrome-stable` 的参数都是 `https://github.com/Yangshifu1024/GitWave`。屏幕上先出现的窗口标题是 Google Chrome and ChromeOS Additional Terms of Service，仓库页面还没画出来。关掉浏览器后关于对话框还在，没有留下浏览器进程。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[条款窗口](linux-github/terms.png) · [关掉之后](linux-github/after.png)

## 第四百二十三步 · 从文件菜单检查更新

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。点菜单栏 File，请求点 (28, 27)。点 Check for Updates，请求点 (90, 112)。没有点设置里的 Check for updates，没有下载，也没有打开发布页。然后按 Escape。

结果：设置打开在 General。自动刷新没有勾上。Updates 里 Automatically check for updates on startup 是勾上的，旁边写着 v0.12.2 · You're up to date。没有出现更新对话框，也没有打开浏览器。一次 Escape 后回到 History。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。[设置](linux-check-updates/open.png) · [关掉之后](linux-check-updates/after.png)

## 第四百二十四步 · 点设置里的检查更新

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。按 Ctrl+, 打开设置。点 Check for updates，请求点 (478, 474)。没有勾自动刷新，没有下载，也没有打开发布页。然后按 Escape。

结果：点之前旁边只写着 v0.12.2。连拍的第一帧指针在按钮上，旁边已经是 v0.12.2 · You're up to date。后面七帧的状态文字没有再变，没有截到 Checking…。没有出现更新对话框，也没有打开浏览器。自动刷新仍没勾上。Escape 后回到 History。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[点之前](linux-update-button/before.png) · [点之后](linux-update-button/clicked.png) · [关掉之后](linux-update-button/after.png)

## 第四百二十五步 · 检查更新停住后失败

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。预览进程的 `HTTPS_PROXY` 指到本机一个只接受连接、不回应的端口。按 Ctrl+, 打开设置。点 Check for updates，请求点 (478, 474)。没有勾自动刷新，没有下载，也没有打开发布页。然后按 Escape。

结果：点下去之后按钮发灰，旁边是 v0.12.2 · Checking…。那个端口接受了一次连接。大约 16 秒后旁边变成 v0.12.2 · Check failed · error sending request，按钮不再发灰。没有出现更新对话框，也没有打开浏览器。自动刷新仍没勾上。Escape 后回到 History。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。[检查中](linux-update-failed/checking.png) · [失败](linux-update-failed/failed.png) · [关掉之后](linux-update-failed/after.png)

## 第四百二十六步 · 检查失败后再试一次

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。预览进程的 `HTTPS_PROXY` 指到本机代理。按 Ctrl+, 打开设置，对话框一直留着。第一次点 Check for updates，请求点 (478, 474)，代理只接受连接、不回应。失败之后让同一个代理开始转发，再点一次同一个按钮。没有勾自动刷新，没有下载，也没有打开发布页。然后按 Escape。

结果：第一次旁边从 v0.12.2 · Checking… 变成 v0.12.2 · Check failed · error sending request。第二次旁边变成 v0.12.2 · You're up to date。没有出现更新对话框，也没有打开浏览器。自动刷新仍没勾上。Escape 后回到 History。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。[检查中](linux-update-retry/checking.png) · [失败](linux-update-retry/failed.png) · [再试](linux-update-retry/retried.png) · [关掉之后](linux-update-retry/after.png)

## 第四百二十七步 · 打开网络设置

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。按 Ctrl+, 打开设置。点 Network，请求点 (320, 242)。没有点 Follow system、Manual 或 Off。然后按 Escape。

结果：Network 被选中。Proxy 下面选中的是 Follow system，旁边是 Manual 和 Off。说明写着 Uses the proxy configured in the OS network settings. Linux follows proxy environment variables. 没有地址框。没有打开浏览器。Escape 后回到 History。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。[网络](linux-network/open.png) · [关掉之后](linux-network/after.png)

## 第四百二十八步 · 悬停手动代理卡片

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有另选提交。按 Ctrl+, 打开设置。点 Network，请求点 (320, 242)。把指针停在 Manual 上，请求点 (697, 236)，没有点击。然后按 Escape。

结果：Follow system 仍是选中的蓝框，边框色仍是 `#0485f7`。Manual 的上边框从 `#cbcbcf` 变成 `#a9a9ae`，底色仍是 `#f4f4f5`。说明文字没变，没有地址框。Escape 后回到 History。仓库标签仍是 seed。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。[悬停](linux-network-hover/hover.png) · [关掉之后](linux-network-hover/after.png)

## 第四百二十九步 · 分支行不再铺固定蓝焦点

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。网页的分支行没有键盘焦点底色。预览原来在 `focus_visible` 上铺 `#dbeaf7`。这一步去掉这层底色。然后点 recovery-eaeb70e，请求点 (90, 328)，只点一次。再按一次 Tab。没有双击，没有检出。

结果：这一行被选中，指针还停在上面，底色是选中悬停 `#c9ddf0`，不是 `#dbeaf7`。历史图里 seed 被选中。Tab 之后焦点框到 Worktrees，分支行没有变成 `#dbeaf7`。侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[点中](linux-branch-focus/selected.png) · [下一停](linux-branch-focus/next.png)

## 第四百三十步 · 显式深色主题接到表面

场景：预览档案写入 `gitwave-theme=dark`，并清掉 `gitwave-palette`。回放仓库 `/tmp/gw-wt-repo` 打开后停在 History。没有点击。截完图删掉这条档案。

结果：标题栏和侧栏是画布色 `#262628`。历史内容区是面板色 `#2a2a2d`。选中的 History 和 main 是强调色 10% 叠在画布上的 `#23303d`。文字走深色主文字 `#efeff1`。`system` 和缺省仍用浅色。浅色 Tide 的深色表面只由单元测试锁住。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完档案里没有 `gitwave-theme`。[深色历史](linux-dark-theme/history.png)

## 第四百三十一步 · 深色 Tide 的画布和强调色

场景：预览档案写入 `gitwave-theme=dark` 和 `gitwave-palette=tide`。回放仓库 `/tmp/gw-wt-repo` 打开后停在 History。没有点击。截完图删掉这两条档案。

结果：标题栏和侧栏是画布色 `#161b20`，整窗有 232638 个这种像素。历史内容区是面板色 `#191f25`。选中标签的下边是强调色 `#3ebab3`，整窗有 382 个这种像素，没有 `#262628`。侧栏选中行是 `#1a2b2f`。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完档案里没有这两条。`system` 仍用浅色。[深色 Tide](linux-dark-tide/history.png)

## 第四百三十二步 · system 跟随 GTK 深色开关

场景：`gsettings` 的 `color-scheme` 是 `default`。写成 `prefer-dark` 时 dconf 报 dbus-launch 失败，值没有变。预览配置 `/tmp/gw-wt-home/.config/gtk-3.0/settings.ini` 写成 `gtk-application-prefer-dark-theme=1`。档案写成 `gitwave-theme=system`，并清掉调色板。回放仓库打开后停在 History。没有点击。截完删掉这个文件和主题档案。

结果：标题栏和侧栏是画布色 `#262628`，整窗 232655 个。历史内容是 `#2a2a2d`。浅色画布 `#ececee` 是 0 个。`prefer-dark` 压过 GTK 开关、`prefer-light` 保持浅色，由单元测试锁住，这次桌面没有改到 gsettings。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完没有这个 ini，档案里也没有主题。[跟随系统](linux-system-dark/history.png)

## 第四百三十三步 · 深色设置里未选中行的悬停

场景：档案写成 `gitwave-theme=dark`，清掉调色板。回放仓库打开后按 Ctrl+,。指针停在未选中的 Network 上，请求点 (320, 242)，没有点击。网页这一行是强调色 5%。原来预览写死 `#e0edf9`。然后按 Escape。截完删掉主题档案。

结果：悬停前整窗没有 `#2f353e`。停上去之后有 5918 个，`#e0edf9` 是 0 个。General 仍是选中的，右边仍是自动刷新，没有地址框。Check for updates 按钮仍是白色 `#ffffff`。Escape 后主题档案已删。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[悬停前](linux-settings-hover/before.png) · [悬停](linux-settings-hover/hover.png)

## 第四百三十四步 · 深色设置里的检查更新按钮

场景：网页的 Check for updates 是描边的次级按钮。预览原来用组件库的默认实心按钮，深色主题也没标成 dark，所以这块是白色 `#ffffff`。这一步改成描边，并把深色主题标成 dark。档案写成 `gitwave-theme=dark`，清掉调色板。打开设置后没有点这个按钮。截完删掉主题档案。

结果：按钮区域的白色 `#ffffff` 从上次的 1889 个变成 0。对话框底色仍是 `#313134`。按钮是深色描边，文字仍是 Check for updates。旁边只写 `v0.12.2`，没有 Checking，也没有 You're up to date。General 仍是选中的。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完没有主题档案。[检查更新](linux-update-button-dark/button.png)

## 第四百三十五步 · 深色关于框里的两个按钮

场景：档案写成 `gitwave-theme=dark`，清掉调色板。点 File，请求点 (28, 27)，再点 About，请求点 (49, 86)。没有点 App Data，也没有点 GitHub。然后按 Escape。截完删掉主题档案。

结果：这两个按钮是深色描边。边是 `#444448`，底色和对话框一样是 `#313134`。按钮带上没有白色。整窗的白色在应用图标上，图标大约在 y 279 到 390。没有打开文件管理器，也没有打开浏览器。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完没有主题档案。[关于](linux-about-dark/about.png)

## 第四百三十六步 · 关于框的版本号和说明

场景：网页的版本号是弱文字，说明是次文字。预览原来分别写死 `#626269` 和 `#535359`。这一步改成调色板的 `text_muted` 和 `text_secondary`。档案写成 `gitwave-theme=dark`，清掉调色板。点 File (28, 27) 再点 About (49, 86)。没有点 App Data，也没有点 GitHub。然后按 Escape。截完删掉主题档案。

结果：版本号 `v0.12.2` 附近有接近弱文字 `#78787e` 的像素。说明附近有接近次文字 `#a8a8ad` 的像素。旧的 `#535359` 是 0，`#626269` 只剩 1 个。两个按钮仍是深色描边。没有打开文件管理器，也没有打开浏览器。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完没有主题档案。[文字](linux-about-text/about.png)

## 第四百三十七步 · 设置里的分区标题和说明

场景：历史行的次要文字已经走弱文字。设置里的分区标题和说明仍写死 `#535359`。网页这两处是 `text-text-muted`。这一步改成调色板的弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。按 Ctrl+, 打开设置。没有点 Check for updates。然后按 Escape。截完删掉主题档案。

结果：说明文字附近有 112 个接近 `#78787e` 的像素。旧的 `#535359` 只剩 8 个。旁边只写 `v0.12.2`，没有 Checking。General 仍是选中的。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。测完没有主题档案。[说明](linux-settings-muted/settings.png)

## 第四百三十八步 · 深色 Pull 确认框的说明

场景：网页 Pull 的说明和 Remote、Branch、Into 标签是 `text-text-secondary`。预览这两处写死 `#535359`。这一步改成调色板的次文字。档案写成 `gitwave-theme=dark`，清掉调色板。点工具栏 Pull，请求点 (1031, 27)。没有勾 Rebase instead of merge，也没有勾 Stash and reapply local changes。点 Cancel，没有点蓝色 Pull。截完删掉主题档案。

结果：说明那几行接近次文字 `#a8a8ad`。整段说明和标签里，接近 `#a8a8ad` 的有 80 个像素，旧的 `#535359` 有 36 个，多在短标签边缘。Remote 是 origin，Branch 是 origin/main，Into 是 main。两个选项都没勾。Cancel 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。测完没有主题档案。[确认框](linux-pull-text/dialog.png) · [取消之后](linux-pull-text/after.png)

## 第四百三十九步 · 深色 Push 确认框的说明

场景：网页 Push 的说明和 Remote、Branch、To 标签是 `text-text-secondary`。预览这两处写死 `#535359`。侧栏分支推送确认框的说明也是同一处写死颜色，这一步一并改成次文字，但没有点开那个确认框。档案写成 `gitwave-theme=dark`，清掉调色板。点工具栏 Push，请求点 (1134, 27)。没有勾 Push tags on this commit，也没有勾 Force push。点 Cancel，没有点蓝色 Push。截完删掉主题档案。

结果：说明那几行接近次文字 `#a8a8ad`。整段说明和标签里，接近 `#a8a8ad` 的有 98 个像素，旧的 `#535359` 有 21 个，多在短标签边缘。Remote 是 origin，Branch 是 main，To 是 origin/main。两个选项都没勾。Cancel 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。测完没有主题档案。[确认框](linux-push-text/dialog.png) · [取消之后](linux-push-text/after.png)

## 第四百四十步 · 深色 Merge 确认框的说明

场景：网页 Merge 的说明和 Merge、Into、Option 标签是 `text-text-secondary`。Already up to date 和检查中是 `text-text-muted`。预览这些地方写死 `#535359`。这一步说明和标签改成次文字，那两条状态改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键 `recovery-eaeb70e`，请求点 (90, 328)，再点 Merge into current，请求点 (150, 692)。没有改选项，没有点蓝色 Merge。点 Cancel，请求点 (464, 522)。截完删掉主题档案。

结果：说明那一行接近次文字 `#a8a8ad`，说明带里接近 `#a8a8ad` 的有 46 个像素，旧的 `#535359` 只有 1 个。状态 Already up to date 接近弱文字 `#78787e`，那一带有 18 个。来源是 `recovery-eaeb70e`，目标是 main，选项仍是 Auto — fast-forward when possible。蓝色 Merge 是灰的，没有点。Cancel 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。本地分支仍是 main、recovery-eaeb70e、replay-wt。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。测完没有主题档案。[菜单](linux-merge-text/menu.png) · [确认框](linux-merge-text/dialog.png) · [取消之后](linux-merge-text/after.png)

## 第四百四十一步 · 深色交互式变基的说明

场景：网页交互式变基的说明、短提交号和“已经是最新”都是 `text-text-muted`。预览的短提交号写死 `#646469`，说明和“已经是最新”没有指定颜色。这一步三处都改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键 `recovery-eaeb70e`，请求点 (90, 328)。没有点 Rebase current onto this，那一项会直接变基。点菜单最后一项 Interactive rebase，请求点 (160, 772)。没有点 Start rebase。点 Cancel，请求点 (800, 469)。截完删掉主题档案。

结果：标题是 Interactive rebase onto recovery-eaeb70e。三条本地分支都是 `eaeb70e`，列表是空的，短提交号没有出现在画面上。说明和 Already up to date with recovery-eaeb70e 接近弱文字 `#78787e`。整段里接近 `#78787e` 的有 241 个像素，旧的 `#646469` 有 67 个。状态那一行接近 `#78787e` 的有 116 个，旧色 11 个。脏工作区警告仍是红色，写着 3 个未提交文件。Start rebase 是灰的，没有点。Cancel 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。本地分支仍是 main、recovery-eaeb70e、replay-wt。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。测完没有主题档案。[确认框](linux-rebase-text/dialog.png) · [取消之后](linux-rebase-text/after.png)

## 第四百四十二步 · 深色保存 stash 的说明

场景：网页 Save stash 的说明是 `text-text-secondary`，Stage new files 下面的小字是 `text-text-muted`。预览分别写死 `#535359` 和 `#6e6e75`。这一步改成次文字和弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。点工具栏 Stash，请求点 (866, 27)。没有输入说明，没有改勾选，没有点 Save Stash，也没有按 Enter。点 Cancel，请求点 (440, 512)。截完删掉主题档案。

结果：标题是 Save stash。说明是 Save your local changes to a new stash。说明那一带接近次文字 `#a8a8ad` 的有 49 个像素，旧的 `#535359` 只有 1 个。小字是 By default stash ignores new files until you stage them，勾选仍是 Stage new files。小字边缘还有接近旧色 `#6e6e75` 的像素。没有点蓝色 Save Stash。Cancel 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。`git stash list` 是空的。本地分支仍是 main、recovery-eaeb70e、replay-wt。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。测完没有主题档案。[确认框](linux-stash-text/dialog.png) · [取消之后](linux-stash-text/after.png)

## 第四百四十三步 · 深色新建分支的说明

场景：重命名框没有说明。网页新建分支的说明是对话框说明，也就是 `text-text-secondary`。预览写死 `#535359`。跟踪和删除确认用的是同一段说明，这一步一起改成次文字，但没有点开那两个框。档案写成 `gitwave-theme=dark`，清掉调色板。右键 `recovery-eaeb70e`，请求点 (90, 328)，再点 New Branch，请求点 (150, 443)。没有点 Create，没有按 Enter。点 Cancel，请求点 (455, 483)。截完删掉主题档案。

结果：标题是 New branch from "recovery-eaeb70e"。说明是 Creates a local branch at this tip; the current branch stays checked out。说明那一带接近次文字 `#a8a8ad` 的有 90 个像素，旧的 `#535359` 是 0。输入框里是 `feature/my-branch`。没有点蓝色 Create。Cancel 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。本地分支仍是 main、recovery-eaeb70e、replay-wt，没有 `feature/my-branch`。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。测完没有主题档案。[确认框](linux-branch-text/dialog.png) · [取消之后](linux-branch-text/after.png)

## 第四百四十四步 · 深色切换分支的说明

场景：网页脏工作区切换框的说明是对话框说明，也就是 `text-text-secondary`。预览写死 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键 `recovery-eaeb70e`，请求点 (90, 328)，再点 Checkout，请求点 (150, 354)。没有点红色 Discard，也没有点蓝色 Stash & switch。点 Cancel，请求点 (440, 453)。截完删掉主题档案。

结果：标题是 Switch to recovery-eaeb70e?。说明是 Working copy has 3 uncommitted files. Discard them, or stash, switch, and re-apply the stash on the new branch。说明那一带接近次文字 `#a8a8ad` 的有 147 个像素，旧的 `#535359` 有 4 个。Cancel 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。`git stash list` 是空的。本地分支仍是 main、recovery-eaeb70e、replay-wt。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。测完没有主题档案。[确认框](linux-switch-text/dialog.png) · [取消之后](linux-switch-text/after.png)

## 第四百四十五步 · 深色新建 worktree 的说明

场景：网页新建 worktree 的说明是对话框说明，字段标签也是 `text-text-secondary`。预览把这两处写死成 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。点 Repository，请求点 (180, 27)，再点菜单最后一项 New worktree，请求点 (160, 230)。没有点 Create，没有按 Enter，没有点浏览。点 Cancel，请求点 (454, 553)。截完删掉主题档案。

结果：标题是 Create Worktree。说明是 Create branch and check out it in a separate worktree。起始分支显示 main，分支名和目录仍是占位符。说明一带接近次文字 `#a8a8ad` 的有 39 个像素，旧的 `#535359` 是 0。Start from 是 53 对 0，Branch name 是 35 对 0。Cancel 的指针落在按钮下沿，对话框关掉，仍停在 History，侧栏 main 仍标 HEAD。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。本地分支仍是 main、recovery-eaeb70e、replay-wt。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git stash list` 是空的。测完没有主题档案。[确认框](linux-worktree-text/dialog.png) · [取消之后](linux-worktree-text/after.png)

## 第四百四十六步 · 深色 SSH 密钥的说明

场景：网页里 agent 未运行和空列表的说明走空状态，是 `text-text-secondary`。添加提示、加载中和指纹是 `text-text-muted`。预览这几处都写死 `#535359`。这一步把前两处说明改成次文字，把提示、加载中和指纹改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。按 Ctrl+, 打开 Settings，点 SSH Keys，请求点 (300, 270)。本机没有 ssh-agent，所以页面停在未运行，指纹和添加提示不在画面上。没有点加号，没有点测试，没有点浏览，也没有点 Check for updates。按 Escape 关掉。截完删掉主题档案。

结果：标题是 ssh-agent is not running。说明是 SSH key features are unavailable. On Windows: start the "OpenSSH Authentication Agent" service; on macOS/Linux: run eval $(ssh-agent) in a terminal。说明一带接近次文字 `#a8a8ad` 的有 452 个像素，旧的 `#535359` 有 1 个。没有 Windows 的启动按钮。Escape 之后设置对话框消失，仍停在 History，侧栏 main 仍标 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git stash list` 是空的。测完没有主题档案。[未运行](linux-ssh-text/dialog.png) · [关掉之后](linux-ssh-text/after.png)

## 第四百四十七步 · 深色 Git hooks 的说明

场景：网页钩子对话框的说明是 `text-sm text-text-secondary`。未选钩子时的提示和实际路径是 `text-text-muted`。预览三处都写死 `#535359`。这一步说明改成次文字，提示和路径改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。点 Repository，请求点 (180, 27)，再点 Hooks，请求点 (160, 200)。没有选钩子，所以路径行不在画面上。没有点 Save，没有插入示例。按 Escape 关掉。截完删掉主题档案。

结果：标题是 Git hooks。说明是 Edit scripts in the repository's configured hooks directory. GitWave edits hooks without executing them。未选提示是 Select a hook on the left to edit it。说明一带接近次文字 `#a8a8ad` 的有 453 个像素，旧的 `#535359` 有 8 个。提示接近弱文字 `#78787e` 的有 112 个，旧色有 2 个。Escape 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。`.git/hooks` 里的文件时间仍是 11 月 30 日，没有写入。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git stash list` 是空的。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。测完没有主题档案。[钩子框](linux-hooks-text/dialog.png) · [关掉之后](linux-hooks-text/after.png)

## 第四百四十八步 · 深色 Git LFS 的说明

场景：网页 LFS 对话框的说明是 `text-sm text-text-secondary`。还没有模式时的提示是 `text-xs text-text-muted italic`。预览两处都写死 `#535359`。这一步说明改成次文字，空列表提示改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。点 Repository，请求点 (180, 27)，再点 LFS，请求点 (160, 170)。没有点 Install，没有点 Track，没有按 Enter。按 Escape 关掉。截完删掉主题档案。

结果：标题是 Git LFS。说明是 Track large files with Git LFS. Patterns are stored in .gitattributes。下面一行绿色写着 LFS filters are wired into this repository。空列表是 No LFS patterns tracked yet。说明一带接近次文字 `#a8a8ad` 的有 353 个像素，旧的 `#535359` 有 8 个。空列表提示接近弱文字 `#78787e` 的有 96 个，旧色有 4 个。`.gitattributes` 仍是 0 字节。Escape 之后对话框消失，仍停在 History，侧栏 main 仍标 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git stash list` 是空的。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。测完没有主题档案。[LFS 框](linux-lfs-text/dialog.png) · [关掉之后](linux-lfs-text/after.png)

## 第四百四十九步 · 深色 .gitignore 编辑说明

场景：网页编辑 `.gitignore` 的说明是对话框说明，也就是 `text-sm text-text-secondary`。预览写死 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。点 Changes，请求点 (70, 145)，再点 Edit .gitignore，请求点 (522, 521)。没有点 Save，没有输入，没有点 Stage All、Unstage All、Amend 或 Commit。按 Escape 关掉。截完删掉主题档案。

结果：标题是 Edit .gitignore。说明是 One pattern per line, relative to the repository root。编辑区是空的。说明一带接近次文字 `#a8a8ad` 的有 323 个像素，旧的 `#535359` 是 0。Escape 之后对话框消失，仍停在 Changes，侧栏 main 仍标 HEAD。仓库里没有 `.gitignore`。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git stash list` 是空的。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。测完没有主题档案。[编辑框](linux-gitignore-text/dialog.png) · [关掉之后](linux-gitignore-text/after.png)

## 第四百五十步 · 深色添加到 .gitignore 的说明

场景：网页这个对话框的说明是 `text-sm text-text-secondary`。模式是 `font-mono text-xs text-text-secondary`。预览两处都写死 `#535359`。这一步都改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。点 Changes，请求点 (70, 145)。右键未跟踪的 `.gitattributes`，请求点 (300, 165)。菜单第一行是红色 Discard changes…，第二行是 Add to .gitignore…。点第二行，请求点 (385, 279)。没有点 Discard，没有点 Add，没有按 Enter。点 Cancel，请求点 (450, 495)。截完删掉主题档案。

结果：标题是 Add to .gitignore。说明是 Appends the chosen pattern to the repo-root .gitignore (shared with collaborators). The file stays on disk but leaves the change list if untracked。选项是 File path，模式是 `.gitattributes`。说明一带接近次文字 `#a8a8ad` 的有 902 个像素，旧的 `#535359` 有 13 个。模式接近次文字的有 248 个，旧色是 0。选中行底色仍是浅色 `#dfe7f0`。Cancel 之后对话框消失，仍停在 Changes，`.gitattributes` 还在未跟踪列表里。没有生成 `.gitignore`，这个文件仍是 0 字节。侧栏 main 仍标 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git stash list` 是空的。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。测完没有主题档案。[确认框](linux-ignore-text/dialog.png) · [取消之后](linux-ignore-text/after.png)

## 第四百五十一步 · 深色忽略范围的选中行

场景：网页选中的忽略范围是 `bg-accent/5`，边是强调色。预览选中行涂成浅色 `#dfe7f0`。这一步改成强调色 5% 叠在抬起表面上。深色原生下这是 `#2f353e`。档案写成 `gitwave-theme=dark`，清掉调色板。点 Changes，请求点 (70, 145)。右键 `.gitattributes`，请求点 (300, 165)。点 Add to .gitignore，请求点 (385, 279)。没有点红色 Discard，没有点 Add，没有按 Enter。点 Cancel，请求点 (450, 495)。截完删掉主题档案。

结果：选中行是 File path / `.gitattributes`。这一行从 y 385 到 420，有 14282 个像素正好是 `#2f353e`。浅色 `#dfe7f0` 的铺底没有了。Cancel 之后对话框消失，仍停在 Changes。没有生成 `.gitignore`，`.gitattributes` 仍是 0 字节，仍是未跟踪。侧栏 main 仍标 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。测完没有主题档案。[选中行](linux-ignore-row/dialog.png) · [取消之后](linux-ignore-row/after.png)

## 第四百五十二步 · 深色删除远端的说明

场景：网页编辑远端没有说明，只有名字、抓取地址和推送地址。删除远端的说明是对话框说明，也就是 `text-sm text-text-secondary`。预览把删除说明写死成 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。展开 Remotes，右键 origin，请求点 (50, 673)。菜单是 Fetch、Edit…、红色 Remove。先点 Edit…，请求点 (100, 716)。没有改字段，没有点 Save，没有点 Fetch。Escape 关掉。再点 Remove，请求点 (110, 767)。没有点红色 Remove，没有按 Enter。点 Cancel，请求点 (450, 441)。截完删掉主题档案。

结果：编辑框标题是 Edit remote "origin"。三个框是 origin、`/tmp/gw-fetch-origin`、push URL 占位符。框里接近旧色 `#535359` 的只有 2 个像素。删除框标题是 Remove remote "origin"?。说明是 The remote configuration is removed. Local branches and commits are not touched。说明一带接近次文字 `#a8a8ad` 的有 510 个像素，旧色有 1 个。Cancel 之后对话框消失。`git remote -v` 仍是 origin 指向 `/tmp/gw-fetch-origin`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git rev-parse --abbrev-ref HEAD` 是 main，`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。测完没有主题档案。[编辑框](linux-remote-text/edit.png) · [删除框](linux-remote-text/dialog.png) · [取消之后](linux-remote-text/after.png)

## 第四百五十三步 · 深色删除分支的标签

场景：网页删除分支对话框里，分支名字左边的 Branch 标签是 `text-sm text-text-secondary`。预览把这个标签写死成 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键 recovery-eaeb70e，请求点 (90, 328)。菜单里红色 Delete 的文字在 y 570 到 581。点它，请求点 (150, 596)。没有点 Merge into current，没有点 Rebase current onto this。没有点红色 Delete，没有按 Enter，没有勾选 Also delete corresponding remote branch。点 Cancel，请求点 (446, 495)。截完删掉主题档案。

结果：对话框标题是 Delete Branch。说明是 Delete local branch from your repository。Branch 标签一带从 y 345 到 375，接近次文字 `#a8a8ad` 的有 60 个像素，其中 (390, 353) 和 (391, 353) 正好是这个颜色。旧色 `#535359` 有 1 个。Cancel 之后对话框消失。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。测完没有主题档案。未勾选且没有对应远端时，复选框底色仍是浅色 `#f0f0f2`。[删除框](linux-branch-delete-text/dialog.png) · [取消之后](linux-branch-delete-text/after.png)

## 第四百五十四步 · 深色删除分支的复选框

场景：网页这个复选框在没有对应远端时禁用。方框本身仍是字段底色，禁用只是把整行变淡。预览把未勾选且禁用的方框写成浅色 `#f0f0f2`。已启用未勾选用的是抬升表面。这一步让禁用未勾选也用抬升表面。档案写成 `gitwave-theme=dark`，清掉调色板。右键 recovery-eaeb70e，请求点 (90, 328)，再点红色 Delete，请求点 (150, 596)。没有勾选 Also delete corresponding remote branch。没有点红色 Delete，没有按 Enter。点 Cancel，请求点 (446, 495)。截完删掉主题档案。

结果：对话框标题仍是 Delete Branch。方框没有勾。方框一带（x 370 到 430，y 400 到 430）没有亮度超过 220 的像素，也没有接近 `#f0f0f2` 的像素。y 406 到 421 每一行比上下的卡片边缘多出来的正好是 `#313134`，加起来 208 个像素。Cancel 之后对话框消失。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。测完没有主题档案。这一行的说明仍写死成 `#848486`，网页无对应远端时用的是 `text-text-muted`。[删除框](linux-branch-delete-check/dialog.png) · [取消之后](linux-branch-delete-check/after.png)

## 第四百五十五步 · 深色删除分支的禁用说明

场景：网页在没有对应远端时，Also delete corresponding remote branch 用 `text-text-muted`。预览把这句禁用说明写死成 `#848486`。这一步改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键 recovery-eaeb70e，请求点 (90, 328)，再点红色 Delete，请求点 (150, 596)。没有勾选。没有点红色 Delete，没有按 Enter。点 Cancel，请求点 (446, 495)。截完删掉主题档案。

结果：对话框标题仍是 Delete Branch。说明 Also delete corresponding remote branch 一带，y 405 到 426、x 412 到 760，距离弱文字 `#78787e` 在 18 以内的有 87 个像素。其中 (414, 415) 是 (120, 119, 125)，距离不超过 2 的一共 4 个。同样范围内距离旧色 `#848486` 的是 0。Cancel 之后对话框消失。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。测完没有主题档案。[删除框](linux-branch-delete-label/dialog.png) · [取消之后](linux-branch-delete-label/after.png)

## 第四百五十六步 · 深色退出确认的说明

场景：网页退出确认的说明是对话框说明，也就是 `text-sm text-text-secondary`。预览把这句说明写死成 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。打开 File，点 Exit，请求点 (40, 143)。没有点 Check for Updates。工作区有未提交文件，所以出现确认框，进程没有直接退出。点 Cancel，请求点 (695, 470)。没有点蓝色 Quit anyway，没有按 Enter。截完删掉主题档案。

结果：对话框标题是 Uncommitted changes。说明是 The following repositories in this workspace have uncommitted changes:。说明一带 y 320 到 380，接近次文字 `#a8a8ad` 的有 415 个像素，旧色 `#535359` 是 0。Cancel 之后蓝色按钮消失，窗口还在。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。测完没有主题档案。文件数 `3 uncommitted file(s)` 仍写死成 `#535359`，这一带旧色有 10 个。网页这里是 `text-xs text-text-muted`。[退出框](linux-quit-text/dialog.png) · [取消之后](linux-quit-text/after.png)

## 第四百五十七步 · 深色退出确认的文件数

场景：网页退出确认里，每个仓库右边的文件数是 `text-xs text-text-muted`。预览把这句写死成 `#535359`。这一步改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。打开 File，点 Exit，请求点 (40, 143)。没有点 Check for Updates。点 Cancel，请求点 (695, 470)。没有点蓝色 Quit anyway，没有按 Enter。截完删掉主题档案。

结果：对话框标题仍是 Uncommitted changes。说明一带仍有 415 个接近 `#a8a8ad` 的像素。文件数 `3 uncommitted file(s)` 一带，y 385 到 420、x 640 到 860，距离弱文字 `#78787e` 在 20 以内的有 19 个像素。最近的 (699, 401) 是 (115, 118, 126)。距离旧色 `#535359` 在 12 以内的是 1。Cancel 之后蓝色按钮消失，窗口还在。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。测完没有主题档案。[退出框](linux-quit-count/dialog.png) · [取消之后](linux-quit-count/after.png)

## 第四百五十八步 · 深色丢弃文件的说明

场景：网页丢弃确认的说明是对话框说明，也就是 `text-sm text-text-secondary`。预览把这句说明写死成 `#535359`。这一步改成次文字。`git stash list` 是空的，所以没有打开贮藏确认。档案写成 `gitwave-theme=dark`，清掉调色板。点 Changes，请求点 (70, 145)。右键未跟踪的 `.gitattributes`，请求点 (300, 165)。红色 Discard changes… 的文字在 y 212 到 224。点它，请求点 (385, 239)。没有点 Add to .gitignore。点 Cancel，请求点 (445, 455)。没有点红色 Delete file，没有按 Enter。截完删掉主题档案。

结果：对话框标题是 Discard changes in ".gitattributes"?。说明是 ".gitattributes" is not tracked by git — discarding deletes the file from disk permanently。说明一带 y 340 到 400，接近次文字 `#a8a8ad` 的有 505 个像素，旧色 `#535359` 是 4。Cancel 之后红色按钮消失，仍停在 Changes。`.gitattributes` 仍是 0 字节，仍是未跟踪。没有生成 `.gitignore`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git log -1` 仍是 `eaeb70e seed`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。测完没有主题档案。[丢弃框](linux-discard-text/dialog.png) · [取消之后](linux-discard-text/after.png)

## 第四百五十九步 · 深色修订确认的说明

场景：网页修订确认的说明是对话框说明，也就是 `text-sm text-text-secondary`。预览把这句说明写死成 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。点 Changes，请求点 (70, 145)，再点 Amend，请求点 (466, 750)。点 Cancel，请求点 (445, 465)。没有点蓝色 Amend，没有点 Commit，没有按 Enter。截完删掉主题档案。

结果：对话框标题是 Amend the most recent commit?。说明是 This rewrites history: staged changes and the edited message will replace your last commit. The previous commit stays recoverable from the Reflog。说明一带 y 330 到 400，接近次文字 `#a8a8ad` 的有 807 个像素，旧色 `#535359` 是 4。main 没有上游，已推送警告不在画面上。那句文字仍写死成 `#535359`，网页是 `text-xs text-text-secondary`。Cancel 之后大块蓝色按钮消失，仍停在 Changes。说明框仍是占位符。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[修订框](linux-amend-text/dialog.png) · [取消之后](linux-amend-text/after.png)

## 第四百六十步 · 深色重置确认的说明

场景：网页重置确认的说明是对话框说明，也就是 `text-sm text-text-secondary`。预览把这句说明写死成 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键 seed，请求点 (275, 159)。菜单第四项是 Reset 'main' to Here…。点它，请求点 (370, 325)。没有点 Checkout，没有点 Cherry-pick。点 Cancel，请求点 (445, 465)。没有点红色 Reset — discard changes，没有按 Enter。截完删掉主题档案。

结果：对话框标题是 Reset "main" to eaeb70e?。说明是 Hard reset: the branch moves and uncommitted changes are discarded. This cannot be undone automatically — the reflog keeps a record。说明一带 y 330 到 395，接近次文字 `#a8a8ad` 的有 733 个像素，旧色 `#535359` 是 3。Cancel 之后红色按钮消失。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。同一次菜单里先点到过 Cherry-pick，Escape 关掉，没有点蓝色 Cherry-pick。[重置框](linux-reset-text/dialog.png) · [取消之后](linux-reset-text/after.png)

## 第四百六十一步 · 深色拣选确认的说明

场景：网页拣选确认的说明是对话框说明，也就是 `text-sm text-text-secondary`。还原确认用的是同一个说明节点。预览把这句说明写死成 `#535359`。这一步改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键 seed，请求点 (275, 159)，再点 Cherry-pick，请求点 (370, 374)。点 Cancel，请求点 (445, 465)。没有点蓝色 Cherry-pick，没有按 Enter。截完删掉主题档案。

结果：对话框标题是 Cherry-pick eaeb70e?。说明是 Applies "seed" onto the current branch as a new commit (original author preserved). The working copy must be clean。说明一带 y 330 到 400，接近次文字 `#a8a8ad` 的有 560 个像素，旧色 `#535359` 是 1。Cancel 之后蓝色按钮消失。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。还原确认这次没有打开。[拣选框](linux-cherry-text/dialog.png) · [取消之后](linux-cherry-text/after.png)

## 第四百六十二步 · 深色还原确认的说明

场景：还原确认和拣选确认共用一句说明，上一句已经改成次文字。这一步在深色下打开还原确认，核对同一句颜色。档案写成 `gitwave-theme=dark`，清掉调色板。右键 seed，请求点 (275, 159)，再点 Revert，请求点 (370, 413)。点 Cancel，请求点 (445, 465)。没有点红色 Revert，没有按 Enter。截完删掉主题档案。

结果：对话框标题是 Revert eaeb70e?。说明是 Creates a commit that undoes "seed" on the current branch. The working copy must be clean。说明一带 y 330 到 400，接近次文字 `#a8a8ad` 的有 488 个像素，旧色 `#535359` 是 2。Cancel 之后红色按钮消失。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[还原框](linux-revert-text/dialog.png) · [取消之后](linux-revert-text/after.png)

## 第四百六十三步 · 深色删除远程分支确认的说明

场景：历史图右键远程分支后的删除确认，说明原先写死 `#535359`。网页同一句走 Modal 的 `text-text-secondary`，所以改成次文字。档案写成 `gitwave-theme=dark`，清掉调色板。右键图上 fetch-replay 这一行的 origin/main，请求点 (890, 131)，再点红色 Delete Remote Branch，请求点 (970, 244)。点 Cancel，请求点 (445, 444)。没有点红色 Delete，没有按 Enter。截完删掉主题档案。

结果：对话框标题是 Delete Remote Branch。说明是 Delete remote branch "origin/main" from the remote. Local branches are not affected。说明一带 y 350 到 400，接近次文字 `#a8a8ad` 的有 449 个像素，旧色 `#535359` 是 2。Cancel 之后红色按钮消失。`git rev-parse origin/main` 仍是 `1f49f4e`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[删除框](linux-ref-delete-text/dialog.png) · [取消之后](linux-ref-delete-text/after.png)

## 第四百六十四步 · 深色空标签行

场景：空的 Stash 区只有标题，View、Apply、Pop、Drop 不在画面上，那些按钮的旧灰色这次碰不到。旁边 Tags 没有标签，空行原先用次文字。网页这句的类是 `text-xs text-text-muted`，所以改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。没有点击。截完删掉主题档案。

结果：侧栏能看到 No tags yet。这一带 y 428 到 452、x 8 到 160，距离弱文字 `#78787e` 在 42 以内的有 92 个像素，次文字 `#a8a8ad` 是 0。最近的像素在 (68, 438)，颜色是 (112, 116, 124)。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。网页空列表时静态分区不画出这句，GPUI 侧栏看得到。[侧栏](linux-tag-empty/sidebar.png)

## 第四百六十五步 · 深色 worktree 路径

场景：侧栏只有主 worktree 时 Worktrees 默认收着。路径原先用次文字。网页路径是 `text-[10px] text-text-muted`，所以改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。点 Worktrees 标题，请求点 (48, 492)。没有点切换，没有点删除。截完删掉主题档案。

结果：展开后能看到 `(main) · main` 和路径 `/tmp/gw-wt-repo`，右侧是 main 标记。路径一带 y 518 到 532、x 28 到 170，距离弱文字 `#78787e` 在 42 以内的有 45 个像素，次文字 `#a8a8ad` 是 0。最近的像素在 (96, 523)，颜色是 (111, 110, 108)。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。分支名仍和标题写在同一句里，网页把 `· main` 单独用弱文字。[侧栏](linux-worktree-path/sidebar.png)

## 第四百六十六步 · 深色 worktree 分支名

场景：worktree 行的 `· 分支名` 原先和标题写在同一句主文字里。网页把分支放在 `text-text-muted font-normal` 里，所以拆出来，改成弱文字、正常字重。档案写成 `gitwave-theme=dark`，清掉调色板。点 Worktrees 标题，请求点 (48, 492)。没有点切换，没有点删除。截完删掉主题档案。

结果：展开后标题是 `(main)`，后面的 `· main` 更暗，右侧仍是 main 标记。标题一带 y 496 到 508、x 30 到 72，距离主文字 `#efeff1` 在 48 以内的有 15 个像素，弱文字是 1。最近的像素在 (51, 501)，颜色是 (229, 232, 233)。分支一带同一高度、x 74 到 130，距离弱文字 `#78787e` 在 48 以内的有 38 个像素，主文字是 0。最近的像素在 (93, 501)，颜色是 (115, 116, 122)。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[侧栏](linux-worktree-branch/sidebar.png)

## 第四百六十七步 · 深色子模块详情

场景：子模块行的地址和短 SHA 原先用次文字。网页这一行是 `text-[11px] text-text-muted`，所以改成弱文字。档案写成 `gitwave-theme=dark`，清掉调色板。侧栏打开时这一行已经展开。没有点 Update，没有点 Deinit，没有点 Add。截完删掉主题档案。

结果：能看到 `vendor/replay`，下面是地址和 `e0ded9d`。详情一带 y 556 到 570、x 40 到 170，距离弱文字 `#78787e` 在 42 以内的有 61 个像素，次文字 `#a8a8ad` 是 0。最近的像素在 (90, 560)，颜色是 (99, 113, 120)。`git submodule status` 仍是 `e0ded9d` 的 `vendor/replay`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。方块图标仍走共用的次文字。[侧栏](linux-submodule-detail/sidebar.png)

## 第四百六十八步 · 深色子模块图标

场景：子模块行的方块图标走共用 `icon()`，颜色是次文字。网页这一枚是 `text-text-muted`。只改这一行，共用函数不动。档案写成 `gitwave-theme=dark`，清掉调色板。侧栏打开时这一行已经展开。没有点 Update，没有点 Deinit，没有点 Add。截完删掉主题档案。

结果：图标一带 y 540 到 562、x 4 到 28，距离弱文字 `#78787e` 在 8 以内的有 24 个像素，次文字 `#a8a8ad` 是 0。(14, 547) 正好是 `#78787e`。`git submodule status` 仍是 `e0ded9d` 的 `vendor/replay`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。同步状态图标仍走共用的次文字。[侧栏](linux-submodule-icon/sidebar.png)

## 第四百六十九步 · 深色子模块同步勾

场景：子模块已同步时的勾原先走共用 `icon()` 的次文字。网页用 `text-success`，深色令牌是 `#3ecf8e`；未同步的警告是 `#e0a04a`。勾放在弱文字节点里面时，父级颜色会盖掉它自己的颜色，所以把它挪到外面。共用 `icon()` 不动。档案写成 `gitwave-theme=dark`，清掉调色板。没有点 Update，没有点 Deinit，没有点 Add。截完删掉主题档案。

结果：`vendor/replay` 下面的勾是绿色。勾一带 y 552 到 570、x 24 到 44，距离 `#3ecf8e` 在 40 以内的有 10 个像素，次文字 `#a8a8ad` 是 0。最近的像素在 (32, 561)，颜色是 (58, 183, 128)。`git submodule status` 仍是 `e0ded9d` 的 `vendor/replay`，所以警告图标不在画面上。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[侧栏](linux-submodule-sync/sidebar.png)

## 第四百七十步 · worktree 标题回到一整段

场景：分支名拆成 flex 子节点之后，`.truncate()` 加在 flex 父级上，省略号不会作用到子节点，长名字会被硬切掉，分支也可能直接消失。改回一整段文字，分支名是这段里的弱文字高亮，正常字重。省略号仍加在这一段上。档案写成 `gitwave-theme=dark`，清掉调色板。点 Worktrees 标题，请求点 (48, 492)。没有点切换，没有点删除。截完删掉主题档案。

结果：展开后仍是 `(main)` 和更暗的 `· main`。标题一带 y 496 到 508、x 30 到 72，距离主文字 `#efeff1` 在 48 以内的有 15 个像素。分支一带同一高度、x 74 到 130，距离弱文字 `#78787e` 在 48 以内的有 55 个像素，主文字是 0。最近的分支像素在 (93, 501)，颜色是 (116, 116, 121)。这条名字很短，画面上看不到省略号。单测确认中文名字后面的 ` · topic` 是同一段里的一个区间。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[侧栏](linux-worktree-title/sidebar.png)

## 第四百七十一步 · 子模块 Add 和 Deinit 用弱文字

场景：网页上 Add submodule 和行内 Deinit 是 `text-text-muted`。Update 是普通幽灵按钮，没有额外的弱文字类。只改这两处按钮字色。档案写成 `gitwave-theme=dark`，清掉调色板。没有点击。截完删掉主题档案。

结果：名称一带 y 538 到 548、x 28 到 100 仍是主文字，距离 `#efeff1` 在 48 以内的有 33 个像素。Update 一带 y 546 到 557、x 110 到 168，主文字 24 个像素，弱文字是 0。最近的 Update 像素在 (144, 550)，颜色是 (226, 233, 238)。Deinit 同一高度、x 170 到 230，距离弱文字 `#78787e` 在 42 以内的有 40 个像素，主文字是 0，次文字是 0。最近的 Deinit 像素在 (207, 550)，颜色是 (119, 115, 116)。Add submodule 一带 y 580 到 602、x 16 到 170，弱文字 147 个像素，主文字是 0。最近的 Add 像素在 (76, 591)，颜色是 (115, 119, 122)。没有点 Add，没有点 Deinit，没有点 Update。`git submodule status` 仍是 `e0ded9d` vendor/replay，前面有空格，表示仍同步。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[侧栏](linux-submodule-actions/sidebar.png)

## 第四百七十二步 · 侧栏导航跟着选中变色

场景：网页上 History / Changes 整行在选中时是主文字，没选中时是次文字，变更数字跟着这一行，不单独着色。共享图标函数仍固定画次文字，所以导航图标自己着成同一行的颜色。档案写成 `gitwave-theme=dark`，清掉调色板。没有点击。截完删掉主题档案。

结果：History 正被选中。图标一带 y 68 到 82、x 8 到 32，距离主文字 `#efeff1` 在 36 以内的有 34 个像素，(15, 69) 是精确的 (239, 239, 241)。标题一带 y 72 到 80、x 32 到 100，主文字 25 个像素。Changes 没被选中。文字一带 y 106 到 116、x 32 到 110，主文字是 0，距离次文字 `#a8a8ad` 在 20 以内的有 13 个像素。最近像素在 (39, 115)，颜色是 (160, 163, 169)。旁边的 3 在 y 104 到 118、x 190 到 224，主文字是 0，最近像素在 (213, 110)，颜色是 (167, 168, 173)，距离次文字 1。Changes 图标仍是精确的次文字。没有点 History，没有点 Changes。`git submodule status` 仍是 `e0ded9d` vendor/replay，前面有空格。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[侧栏](linux-nav-ink/sidebar.png)

## 第四百七十三步 · 工具栏分支图标用强调色

场景：网页上当前分支图标是 `text-branch-current`，也就是强调色。分支名是中等字重的主文字。上游是 12px 弱文字。分离头的提交图标和 `detached @` 是弱文字。超前、落后是成功色和警告色的小芯片，分离头时不显示。共享图标函数仍固定画次文字，所以这一行自己画图标。档案写成 `gitwave-theme=dark`，清掉调色板。没有点击，没有设上游。截完删掉主题档案。

结果：图标一带 y 62 到 76、x 330 到 372，距离 GPUI 深色强调色 `#0485f7` 在 40 以内的有 25 个像素，次文字是 0。(347, 65) 是精确的 (4, 133, 247)。名字一带同一高度、x 368 到 450，距离主文字 `#efeff1` 在 36 以内的有 11 个像素，次文字是 0。最近的名字像素在 (381, 75)，颜色是 (233, 233, 233)。网页深色的 `--color-branch-current` 是 `#0a84ff`，GPUI 深色强调色仍是 `#0485f7`。这条检出没有上游，画面上没有箭头，也没有超前或落后芯片，也不是分离头。没有点分支名。`git submodule status` 仍是 `e0ded9d` vendor/replay，前面有空格。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[工具栏](linux-branch-indicator/toolbar.png)

## 第四百七十四步 · 工具栏搜索和聚焦用主文字

场景：网页上 Search commits 和 Focus diff 都是小号幽灵按钮。幽灵按钮的前景是 `--default-foreground`，也就是主文字，图标跟着按钮走。字号是 12px，字重是 medium。共享图标函数仍固定画次文字，所以这两个按钮自己画图标。档案写成 `gitwave-theme=dark`，清掉调色板。没有点击。截完删掉主题档案。

结果：搜索图标一带 y 62 到 76、x 970 到 1010，距离主文字 `#efeff1` 在 32 以内的有 16 个像素。最近像素在 (994, 71)，颜色是 (235, 235, 237)。搜索文字一带 y 64 到 76、x 1008 到 1095，主文字 13 个像素，距离次文字 `#a8a8ad` 在 12 以内的是 0。Focus 图标一带 y 62 到 76、x 1095 到 1140，主文字 27 个像素，次文字是 0。最近像素在 (1123, 65)，颜色是 (238, 238, 240)。Focus 文字一带 y 64 到 76、x 1145 到 1190，主文字 4 个像素，次文字是 0。最近像素在 (1175, 69)，颜色是 (233, 237, 232)。没有点搜索，没有点 Focus。悬停底色这次没有把指针放上去。`git submodule status` 仍是 `e0ded9d` vendor/replay，前面有空格。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[工具栏](linux-toolbar-ghost/toolbar.png)

## 第四百七十五步 · 侧栏开关用主文字

场景：网页上收起侧栏是小号幽灵按钮，里面只有 `PanelLeftClose`。幽灵按钮的前景是主文字，图标跟着按钮走。共享图标函数仍固定画次文字，所以这个按钮自己画图标。档案写成 `gitwave-theme=dark`，清掉调色板。没有点击，侧栏保持打开。截完删掉主题档案。

结果：图标一带 y 60 到 78、x 230 到 270，距离主文字 `#efeff1` 在 32 以内的有 12 个像素，距离次文字 `#a8a8ad` 在 12 以内的是 0。最近的主文字像素在 (247, 64)，颜色是 (233, 233, 235)。侧栏里的 History 标题仍在，说明没有收起。没有点开关。`git submodule status` 仍是 `e0ded9d` vendor/replay，前面有空格。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[工具栏](linux-sidebar-toggle/toolbar.png)

## 第四百七十六步 · 历史文件图标用主文字

场景：网页上历史文件树的文件、文件夹和折叠箭头没有单独的颜色类，跟着 `.workbench-file` 走，那一行本身也没有设颜色，所以是主文字。展开和收起是幽灵按钮，图标也是主文字。共享图标函数仍固定画次文字，所以文件树自己画这些图标。标题 `Changed files` 仍是次文字，和网页的小节标题一样。档案写成 `gitwave-theme=dark`，清掉调色板。点历史里的 seed，请求点 (320, 155)，只打开这一提交的差异。截完删掉主题档案。

结果：出现 `Changed files 1` 和 `README.md`。文件图标一带 y 500 到 528、x 230 到 268，距离主文字 `#efeff1` 在 32 以内的有 13 个像素。最近像素在 (262, 509)，颜色是 (235, 235, 237)。文件名一带同一高度、x 268 到 360，出现精确的 (239, 239, 241)。标题一带 y 468 到 490、x 240 到 420，次文字 `#a8a8ad` 有 39 个像素，(322, 475) 是精确的 (168, 168, 173)。seed 只有 `README.md`，没有文件夹，所以折叠箭头和展开、收起都不在画面上。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git submodule status` 仍是 `e0ded9d` vendor/replay，前面有空格。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。[文件树](linux-history-file/files.png)

## 第四百七十七步 · 从工作台打开外部终端

场景：交接里外部终端已经接上，但没有点开真实程序。这台机器有 `/usr/bin/xfce4-terminal`，没有 vscode、zed 或 vscodium。预览档案先没有记住终端。标题栏 Terminal 打开菜单后启动 Xfce Terminal，成功后把 `terminal` 记成 `xfce4-terminal`。再点标题栏上的 Xfce Terminal，又启动一次。没有在终端里输入。关掉终端。档案写成 `gitwave-theme=dark`，清掉调色板。测完删掉主题档案。

结果：第一次启动后 `external_tools` 是 `terminal|xfce4-terminal`。第二次进程命令是 `/usr/bin/xfce4-terminal --working-directory /tmp/gw-wt-repo`，`/proc/<pid>/cwd` 是 `/tmp/gw-wt-repo`。终端提示符是 `ubuntu@cursor:/tmp/gw-wt-repo$`，后面没有命令。关掉后进程不在。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git log -1` 仍是 `eaeb70e seed`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。编辑器没有点开。[终端](linux-external-terminal/launched.png)

## 第四百七十八步 · 从工作台打开外部编辑器

场景：这台机器没有 vscode、zed 或 vscodium。外部编辑器按 PATH 上的 `code`、`zed`、`codium` 识别。这次只在 `/tmp/gw-editor-bin` 放了一个可执行的 `code`，它把工作目录和参数写到文件里然后等待，不改仓库。预览进程的 PATH 把这个目录放在前面。标题栏点 Editor，请求点 (534, 27)，菜单出现 Visual Studio Code。再点这一项，请求点 (580, 51)。没有点 Terminal、Fetch、Pull、Push 或 Stash。启动后杀掉这个进程。档案写成 `gitwave-theme=dark`，清掉调色板。测完删掉主题档案。

结果：菜单只列出 Visual Studio Code。进程命令是 `/bin/sh /tmp/gw-editor-bin/code /tmp/gw-wt-repo`。脚本记下的工作目录和 `/proc/<pid>/cwd` 都是 `/tmp/gw-wt-repo`，参数只有这个路径。关掉后进程不在。`external_tools` 增加 `editor|vscode`，原来的 `terminal|xfce4-terminal` 还在。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git worktree list` 仍只有 `/tmp/gw-wt-repo`。`git branch -vv` 仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，当前分支是 main。`git rev-parse origin/main` 仍是 `1f49f4e`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git submodule status` 仍是 `e0ded9d` vendor/replay，前面有空格。`git stash list` 是空的。`.gitattributes` 仍是 0 字节，没有 `.gitignore`。测完没有主题档案。这不是安装好的 Visual Studio Code，只证明工作台会按这个名字启动 PATH 上的程序。[菜单](linux-external-editor/menu.png) · [点开之后](linux-external-editor/after.png)

## 第四百七十九步 · 三端预览任务在 40bec1d 通过

场景：P1 里早先的 Windows 预览任务失败过，后来的修改还没有结果，而且那次运行没有 Windows 安装包。查 `cursor/gpui-new-worktree-181d` 上最近一次成功的 GPUI preview，运行号 46596938000，提交 `40bec1d`。这个提交是当前 HEAD 的祖先。之后的提交是字色和验收记录。查询时当前 HEAD `59ae4ad` 的运行 46608236984 还在排队，不能当成这次的结果。

结果：三个任务都是 success。Ubuntu `preview (ubuntu-24.04)` 上传了 Linux preview DEB 和 AppImage，AppImage 冒烟通过。macOS `preview (macos-15)` 跑完 `cargo fmt`、Clippy、`cargo test`、Clone 边界测试和 `cargo build --locked`，安装包步骤被跳过。Windows `preview (windows-latest)` 同样跑完这几项，`cargo build --locked` 在 07:20 UTC 结束。DEB、AppImage 和它们的上传步骤在 Windows 上是 skipped。工作流只在 Ubuntu 上打包，没有 Windows 安装包步骤，所以这次成功运行仍然没有 Windows 安装包。签名、arm64 和当前 HEAD 的三端结果还不在这次记录里。[运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46596938000)

## 第四百八十步 · xfwm4 上用上自绘标题栏

场景：第四百七十七步的整屏截图是 Openbox。窗口上面有一条浅色系统标题栏。应用启动时请求的是客户端装饰。GPUI 在 X11 上要窗口管理器公布 `_GTK_FRAME_EXTENTS`，才会去掉系统标题栏并画出自己的最小化、最大化和关闭。这次预览改在 xfwm4 下打开，没有点击。档案写成 `gitwave-theme=dark`，清掉调色板。测完删掉主题档案。

结果：Openbox 那张整屏在 y 38 到 48 有一条浅色栏，采样是 (234, 233, 232)。xfwm4 的 `_NET_SUPPORTED` 里有 `_GTK_FRAME_EXTENTS`。同一窗口的 `_MOTIF_WM_HINTS` 是 `0x2, 0x0, 0x0, 0x0, 0x0`，`_GTK_FRAME_EXTENTS` 是 20, 20, 20, 20，`_NET_FRAME_EXTENTS` 是 0, 0, 0, 0。整屏 y 0 到 48 没有那条浅色栏。深色栏右端、Push 右边是最小化、最大化和关闭。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`。`git status` 仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`git rev-parse origin/main` 仍是 `1f49f4e`。测完没有主题档案。Openbox 上的浅色栏还在第四百七十七步那张图里。[xfwm4](linux-client-decorations/xfwm4.png) · [窗口按钮](linux-client-decorations/controls.png)

## 第四百八十一步 · f5695cf 的三端预览通过

场景：P1 上次记下的成功运行是 `40bec1d` 的 46596938000。之后的字色、终端、编辑器和那次记录都进了 `f5695cf`。查这个提交的 GPUI preview，运行号 46608445247。记录时更新的 `e158bfc` 运行 46609228317 还在排队，不能当成这次的结果。

结果：三个任务都是 success。Ubuntu `preview (ubuntu-24.04)` 跑完格式、Clippy、测试和 Clone 边界测试，构建了 DEB 和 AppImage，上传两份产物，AppImage 冒烟通过。macOS `preview (macos-15)` 和 Windows `preview (windows-latest)` 都跑完格式、Clippy、测试、Clone 边界测试和 `cargo build --locked`。DEB、AppImage 和上传步骤在这两个系统上是 skipped。工作流没有 Windows 安装包步骤，所以这次成功运行仍然没有 Windows 安装包。没有把这两份 Linux 产物下载到本机再解包。签名、arm64 和 `e158bfc` 的结果还不在这次记录里。[运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46608445247)

## 第四百八十二步 · 解包 f5695cf 的 Linux 预览产物

场景：运行 46608445247 上传了 Linux preview DEB 和 AppImage。下载这两个 artifact，解包，比较里面的 `gitwave-gpui`，看动态库和用法，再用一个空的家目录在 Xvfb 下启动 8 秒。不用回放仓库的家目录。

结果：DEB 是 `gitwave-gpui-preview_0.12.2~gpui1_amd64.deb`，23,785,356 字节，SHA-256 是 `71f9dbf24676f5ce5d3b3607c2db8c35df08acf4a8d0d6e095999cf2e19c506d`。AppImage 是 `GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage`，29,833,720 字节，SHA-256 是 `3fe4b668eab8aa0987bca30e6b40a5a58821e3518cc5050e0cfc7121757b44be`。两个包里的 `gitwave-gpui` SHA-256 都是 `b4de1cabecd0e8995ef034d99dccc9a395d64207bf133a3705d87942e0e9b40d`，和运行 46465395934 里那份 `5291b43528d4c10426a1702ed3557fdc109a3069f23e3a500fea79edc586e845` 不同。版本号仍写着 `0.12.2~gpui1`。桌面项和 `AppRun` 都用 `--preview-profile`。`ldd` 没有缺失库。无参数退出码是 1，输出是用法。Xvfb 下启动到超时被结束，退出码 124，标准错误是空的。`layout.db` 和 `state.db` 的 `quick_check` 都是 ok。回放仓库仍是 `eaeb70e`，origin/main 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。产物 zip 里没有签名文件。没有 Windows 安装包。

## 第四百八十三步 · History 里打开 Blame

场景：原版差异工具栏有 Blame，注释走共享的 `blame_file`，对象是工作区里的当前文件。GPUI 的 History 和 Changes 之前没有这个入口。这次在 Linux 上打开回放仓库 seed 提交的 README.md，点 Blame，再对照 `git blame`。没有点 Show diff，也没有点 Fetch、Pull、Push 或 Stash。

结果：差异工具栏出现 Blame。点开后这一行是蓝色短提交号 `eaeb70e`、作者 Replay、行号 1、内容 `seed`。`git blame README.md` 是 `^eaeb70e 1) seed`。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`.gitattributes` 仍是 0 字节。`git stash list` 是空的，`git reflog -1` 仍是 `eaeb70e HEAD@{0}`，worktree 仍只有 `/tmp/gw-wt-repo`，子模块仍是 `e0ded9d`。Changes 用同一个按钮，这次没有再点。Stash 差异不放这个按钮。注释的是工作区文件，不是所选历史提交单独的那一版；这次 README.md 和工作区一致。[差异](linux-blame/diff.png) · [注释](linux-blame/view.png)

## 第四百八十四步 · ffa9d04 的三端预览通过

场景：Blame 之前的文档提交 `ffa9d04` 跑完 GPUI preview。运行号 46609540386。这次提交没有改 Rust 源码，所以没有再下载 DEB 和 AppImage。

结果：`preview (ubuntu-24.04)`、`preview (macos-15)`、`preview (windows-latest)` 都是 success。Bugbot 完成审查，没有发现问题。Security Reviewer 和 Approval Agent 也是 success。签名、arm64 和 Windows 安装包仍不在这次运行里。[运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46609540386)

## 第四百八十五步 · 没有 AI 服务商时不生成提交说明

场景：原版 Changes 的提交框有 Generate。没有配置 AI 服务商时先问要不要去设置，不把差异发出去。GPUI 之前没有这个按钮。回放工作区的 `settings_json` 是 `{"prompt_templates":{}}`。Linux 上打开 Changes，点 Generate，再点 Not now。没有点 Configure、Commit、Amend、Stage 或 Unstage。

结果：对话框标题是 AI provider not configured，说明是 This workspace has no AI provider. Would you like to configure one now? 点 Not now 后对话框关掉，提交框仍是占位符 `feat: your commit message here…`。工作区设置仍是 `{"prompt_templates":{}}`。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。`.gitattributes` 仍是 0 字节。`git reflog -1` 仍是 `eaeb70e HEAD@{0}`，`git stash list` 是空的，子模块仍是 `e0ded9d`。已配置服务商时会调用原来的 `generate_commit_message` 把建议写入提交框，这次没有服务商，所以没有发出请求。没有点 Configure，设置窗口没有打开。[提交框](linux-commit-message/changes.png) · [询问](linux-commit-message/dialog.png) · [关掉之后](linux-commit-message/dismissed.png)

## 第四百八十六步 · Blame 单独滚动，返回按钮跟随语言

场景：Bugbot 在 `39bb6a5` 上指出两件事。Blame 和差异共用同一个 `UniformListScrollHandle`，差异按区块滚动，Blame 按行，滚过的差异再打开 Blame 可能停在最后一行之后，而且列表没有滚动条。返回按钮写死了 `Show diff`，中文界面也会显示英文。

结果：每次打开 Blame 都新建自己的滚动位置，列表外包了一条垂直滚动条。返回按钮改用已有的 `diff.preview.back`，英文是 Back to diff，中文是返回 diff。Linux 上再次打开 seed 的 README.md 注释，第一行 `seed` 就在视口里，右上角是 Back to diff。没有点它。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[返回](linux-blame/back.png)

## 第四百八十七步 · Branch 菜单打开 PR 描述

场景：原版 Branch 菜单有 PR，用来起草说明并核对 GitHub 目标，只有再点创建才会调用 `gh`。GPUI 之前没有这个菜单。回放仓库的 origin 不是 github.com，工作区也没有 AI 服务商。Linux 上点 Branch → PR，再点 Review GitHub PR，然后按 Escape。没有点 Create on GitHub。

结果：对话框标题是 AI PR description。生成立刻失败，红字是 No AI provider is configured for this workspace，没有发出请求。Review 只读本地 origin，红字是 A github.com origin remote is required。创建按钮没有出现。Escape 后对话框关掉。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。已配置服务商且 origin 是 github.com 时，创建仍要再点一次 Create on GitHub；这次两条都没满足，所以没有调用 `gh`。[菜单](linux-pr/menu.png) · [说明](linux-pr/dialog.png) · [核对](linux-pr/review.png) · [关掉](linux-pr/closed.png)

## 第四百八十八步 · 生成说明时不能提交，提交后不再恢复旧草稿

场景：Bugbot 在 `8b47179` 上指出两件事。Generate 还在飞的时候 Commit 和 Amend 仍能点，返回的建议会写进已经开始提交的输入框。Generate 成功后记住的旧草稿只在点 Restore draft 时清掉，提交成功并清空输入框后，这个按钮还在，下一次会把生成前的文字贴回去。

结果：`can_commit` 在生成期间返回 false，Amend 同样停用。开始提交时作废这一次生成请求。建议返回时如果请求已经作废，或者索引写入还没结束，就不再写入输入框。提交成功并清空输入框时同时清掉 `previous_message`。没有在回放仓库里点 Commit 或 Amend。`cargo clippy --all-targets -- -D warnings` 通过。

## 第四百八十九步 · 提交说明可以先在本机预览

场景：原版在提交标题上有 Preview prompt。它先在本机拼好解释这条提交的系统消息和用户消息，关掉就丢掉，不发给服务商。GPUI 的提交标题之前没有这个入口。Linux 上选中 seed，点 Preview prompt，再点 Cancel。

结果：对话框标题是 Preview prompt。系统消息是解释提交的说明，并写着 Always respond in English。用户消息里有提交说明 seed，以及 README.md 的变更。点 Cancel 后对话框关掉。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。这个对话框没有发送按钮。[标题](linux-commit-explain/header.png) · [预览](linux-commit-explain/dialog.png) · [关掉](linux-commit-explain/closed.png)

## 第四百九十步 · 迟到的 PR 说明不盖草稿，创建成功后不能再创建

场景：Bugbot 在 `29ec87c` 上指出两件事。Branch → PR 一开始就生成说明，但标题、正文和 Review 仍能改，返回结果总是写回输入框，包括用户已经改过、核对过或创建成功之后。创建成功后 `published` 记下了地址，创建按钮却还在，再点会再开一个 pull request。原版在生成期间停用这些字段，创建成功后用地址换掉创建按钮。

结果：生成期间标题、正文和 Review 停用。返回的说明只在标题和正文都还是空的、而且尚未核对或创建时写入。创建条件把已创建、正在创建和正在生成都排除。创建成功后不再渲染创建按钮，只留下地址。两条单元测试覆盖空草稿、已改草稿、已核对、已创建，以及创建按钮在成功后和生成期间保持关闭。没有在回放仓库里点 Create on GitHub。`cargo clippy --all-targets -- -D warnings` 通过。

## 第四百九十一步 · Branch 菜单可以先在本机预览 PR 说明

场景：原版 Branch 菜单有 Preview PR description prompt。它只在本机准备说明，不发给服务商。GPUI 的 Branch 菜单之前只有 PR，一点开就去生成。回放仓库的 `main` 是 `eaeb70e`，`origin/main` 是它后面的 `1f49f4e`，当前分支没有可描述的新提交。Linux 上点 Branch，再点 Preview PR description prompt，然后按 Escape。没有点旁边的 PR。

结果：对话框标题是 Preview prompt。红字是 No commits ahead of origin/main — nothing to describe。没有出现 AI provider，也没有创建按钮。Escape 后对话框关掉。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-pr-preview/menu.png) · [预览](linux-pr-preview/dialog.png) · [关掉](linux-pr-preview/closed.png)

## 第四百九十二步 · PR 说明可以复制到剪贴板

场景：原版 PR 对话框可以复制标题、正文和全部。空的时候按钮停用，生成期间也停用。GPUI 之前没有这些按钮。Linux 上点 Branch → PR。没有服务商，标题和正文都空着，三个复制按钮都是停用的。在正文里键入 `replay-title`，点 Copy description。没有点 Review，也没有点 Create on GitHub。

结果：状态栏是 Description copied to clipboard。系统剪贴板读出来是 `replay-title`。标题仍是空的，Copy title 保持停用。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[空表单](linux-pr-copy/dialog.png) · [键入](linux-pr-copy/typed.png) · [已复制](linux-pr-copy/copied.png)

## 第四百九十三步 · 预览对话框提前关掉时丢掉句柄

场景：Bugbot 在 `f36ea1c` 上指出，说明还在准备时关掉预览对话框，`preview` 还没记下 id，`dismiss` 不会删进程里的那条。完成回调只在实体还在时丢掉它；实体已经释放时，这个 `Result` 被忽略，后台任务放进进程的说明（含提交或 PR 差异）就留着。

结果：准备好的 id 先放进一个会在 Drop 时 `discard` 的槽。对话框确实接住并显示之后才清掉这个槽，之后仍由关闭时丢掉。对话框已经关掉，或者实体已经不在，槽里的 id 会在回调结束时丢掉。单元测试覆盖接住后清空、没接住时保留待丢的 id。没有在回放仓库里点发送。`cargo clippy --all-targets -- -D warnings` 通过。

## 第四百九十四步 · Branch 菜单可以新建分支，取消不留下分支

场景：原版 Branch 菜单有 New、Pull、Push。GPUI 的 Branch 菜单之前只有预览说明和 PR。New 要从当前检出的提交打开创建框，并且不能在仓库视图的 update 里再读它，否则会 panic。Linux 上点 Branch，再点 New，然后按 Escape。没有点 Pull、Push 或 Create。

结果：菜单五项是 New、Pull、Push、Preview PR description prompt、PR。对话框标题是 New branch from "main"，说明会在这个提交上建本地分支，当前分支保持检出。Escape 后对话框关掉。分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。Pull 和 Push 只出现在菜单里，这次没有点开。[菜单](linux-branch-menu/menu.png) · [新建](linux-branch-menu/new.png) · [关掉](linux-branch-menu/closed.png)

## 第四百九十五步 · Branch 菜单的 Pull 可以打开，取消不会快进

场景：Branch 菜单的第二项是 Pull。打开后只点 Cancel，确认回放仓库的 main 没有从 `eaeb70e` 快进到 `origin/main` 的 `1f49f4e`。

结果：对话框标题是 Pull，远程是 origin，分支是 origin/main，目标是 main。Rebase instead of merge 和 Stash and reapply local changes 都没有勾上。点了左边的 Cancel，没有点蓝色的 Pull，也没有按 Enter。对话框关掉。HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。分支仍是 main、recovery-eaeb70e、replay-wt。状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。Push 仍只出现在菜单里，这次没有点开。[菜单](linux-branch-pull/menu.png) · [对话框](linux-branch-pull/dialog.png) · [关掉](linux-branch-pull/closed.png)

## 第四百九十六步 · Branch 菜单的 Push 可以打开，取消不会推送

场景：Branch 菜单的第三项是 Push。打开后只点 Cancel，确认回放仓库和远端都没有被改写。

结果：对话框标题是 Push，远程是 origin，分支是 main，目标是 origin/main。Push tags on this commit 和 Force push 都没有勾上。点了左边的 Cancel，没有点蓝色的 Push，也没有按 Enter。对话框关掉。HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，`origin/main` 和远端仓库仍是 `1f49f4e`。分支仍是 main、recovery-eaeb70e、replay-wt。状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[菜单](linux-branch-push/menu.png) · [对话框](linux-branch-push/dialog.png) · [关掉](linux-branch-push/closed.png)

## 第四百九十七步 · 提交头的 Explain 在没有服务商时只显示错误

场景：原版提交头的 Explain 会立刻请求说明。回放工作区没有 AI 服务商。Linux 上选中 seed，点 Explain，再点 Cancel。没有点 Regenerate 或 Copy。

结果：对话框标题是 Explain: seed，说明这只是建议，不会改仓库。红字是 No AI provider is configured for this workspace。Cancel 关掉对话框。请求在解析服务商时就失败，没有发出网络请求。较新的一次请求会丢掉上一次结果。HEAD 仍是 `eaeb70e`，reflog 没变，`origin/main` 仍是 `1f49f4e`。状态仍是 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。[提交头](linux-commit-explain-send/header.png) · [错误](linux-commit-explain-send/dialog.png) · [关掉](linux-commit-explain-send/closed.png)

## 第四百九十八步 · 设置可以保存并清掉工作区的 AI 服务商

场景：原版可以给工作区选择 OpenAI、Anthropic 或 Ollama。GPUI 的设置之前只有 General、Network、SSH Keys。Linux 上从 File → Settings 打开 AI provider。先保存 Ollama，再保存 Not configured。没有点 Offline mode，也没有点 Check for updates。密钥、备用服务商和提示模板不在这一节里。

结果：页面标题是 AI provider · Replay。一开始选中 Not configured。选 Ollama 再点 Save 后，状态栏式提示是 AI settings saved，档案里的 `ai_provider` 是 `ollama`，原有提示模板还在。再选 Not configured 并保存后，`ai_provider` 是空。没有填写模型，也没有改离线开关。HEAD 仍是 `eaeb70e`，reflog 没变，`origin/main` 仍是 `1f49f4e`。测完把档案写回原来的 `{"prompt_templates":{}}`。[未配置](linux-ai-settings/empty.png) · [已保存 Ollama](linux-ai-settings/ollama.png) · [已清掉](linux-ai-settings/cleared.png)

## 第四百九十九步 · 分离头可以新建分支，系统菜单按准备状态启用

场景：Bugbot 指出 Branch → New 在分离头上直接禁用，即使当前提交还在。macOS 系统菜单则只要选了仓库就把 New、Pull、Push 都启用，点下去没有反应。

结果：有提交的分离头可以打开新建框，建议名是短 sha。未出生或没有提交仍然禁用。有名字的分支仍用分支名。macOS 菜单的这三项跟窗口菜单使用同一组条件，仓库状态或同步忙闲变化时会重建。单测覆盖分离头、具名分支、未出生和空提交。没有在桌面把回放仓库切成分离头。订阅回报提交 `58ed21e` 的九项检查都通过；这一步的修复在那次检查之后。

## 第五百步 · 工作区可以保存和清空提示模板

场景：AI provider 页原先只能改服务商、模型和离线开关，五条提示模板还留在原处。Linux 上打开 Settings → AI provider，在 Commit message 写入 `replay-rule`，滚到蓝色 Save 后保存。没有点 Offline mode，也没有改服务商。

结果：档案里 `prompt_templates.commit` 是 `replay-rule`，其余四条是空，`ai_provider` 仍是 null。再选中这条并清空后保存，五条都是空，状态栏出现 AI settings saved。截图在 `linux-ai-templates/typed.png`、`saved.png`、`cleared.png`。测完把 Replay 的 `settings_json` 写回 `{"prompt_templates":{}}`。密钥和故障转移仍没有编辑入口。回放仓库 HEAD 仍是 `eaeb70e`。

## 第五百零一步 · 设置保存不再互相打断

场景：Bugbot 在 `9e278eb` 上指出四处。工作区读取失败后 Save 仍可用，会把空白默认值写回去。Escape 等待 AI 保存，但代理保存结束时不等 AI，还会提前清掉关闭请求。改模型后 “AI settings saved” 还留着。离线开关在加载、保存或没有工作区时仍能点。

结果：读取失败时不把页面标成已加载，Save 保持禁用。两边的保存都要等对方和偏好写入结束，失败或仍在忙时不取走关闭请求。模型框和五条模板一改就清掉已保存提示。离线开关跟其他控件使用同一组禁用条件，处理函数里再挡一次。单测覆盖忙碌、失败和成功三种关闭请求。没有在桌面改回放档案，也没有回复 Bugbot。

## 第五百零二步 · 工作区可以保存和清空故障转移

场景：AI provider 页原先不能编辑故障转移。Linux 上打开 Settings → AI provider，点 Add fallback。新的一行默认是 Ollama。在模型框写入 `llama` 后保存。没有点 Offline mode，也没有改主服务商。

结果：档案里 `ai_failover` 只有 `{provider: ollama, model: llama}`，`ai_provider` 仍是 null，五条模板仍是空。再点 Remove 并保存，`ai_failover` 是空数组。截图在 `linux-ai-failover/typed.png`、`saved.png`、`cleared.png`。未知服务商会被丢掉，空模型和空地址存成 null，顺序保留。测完把 Replay 的 `settings_json` 写回 `{"prompt_templates":{}}`。密钥仍没有编辑入口。回放仓库 HEAD 仍是 `eaeb70e`。

## 第五百零三步 · 工作区可以把 API 密钥放进钥匙串再清掉

场景：选了 OpenAI 或 Anthropic 之后，模型下面出现掩码输入框。空白不写入，Ollama 和未配置不出现这个框。Linux 上点到 Anthropic，输入一把一次性密钥并保存。没有点 Offline mode。

结果：第一次保存时预览会话没有默认钥匙串，界面是红色的 Secret Service: no result found，服务商已经写成 anthropic，钥匙串里没有条目。把会话集合设成默认后再保存，钥匙串里有 `gitwave.ai` / `ws-replay:anthropic`，内容和输入一致，界面写 AI settings saved。截图在 `linux-ai-key/typed.png`、`saved.png`。点 Clear stored key 之后这条没了，占位符回到 API key。再把主服务商改回未配置并保存。测完把 Replay 的 `settings_json` 写回 `{"prompt_templates":{}}`。验收记录不收录密钥原文。回放仓库 HEAD 仍是 `eaeb70e`。

## 第五百零四步 · 保存过程中不能改服务商

场景：Bugbot 在 `3d64968` 上指出主服务商按钮的点击处理没有检查页面是否可编辑。按钮本身在加载和保存时是禁用的，但处理函数仍会写入 `ai_choice`。进行中的保存用的是点保存时抄下来的选择，不会自动重试。

结果：点击处理现在和离线开关、故障转移一样，不可编辑时直接返回。已经交给这次保存的选择不会被中途点选换掉。没有在桌面改回放档案，也没有回复 Bugbot。

## 第五百零五步 · 可以探测本机 Ollama 并保存基址

场景：Ollama 需要一个基址，并列出本机模型。GPUI 的后台执行器不是 Tokio，直接 `await probe_ollama` 会在没有 reactor 时 panic。Linux 上打开 Settings → AI provider，选 Ollama，在基址框写入 `http://127.0.0.1:11435`。本机这个端口上的桩只回答 `GET /api/tags`，模型名是 `llama3.2`。点 Detect Ollama，再滚到 Save 保存。然后改回 Not configured，清空基址再保存。没有点 Offline mode，也没有输入密钥。

结果：探测改到本机 Tokio 运行时上 `block_on`。界面列出 `llama3.2`，Save 上方是 Found 1 local model(s)。保存后档案里 `ai_provider` 是 `ollama`，`ai_base_url` 是 `http://127.0.0.1:11435`，`ai_offline` 仍是 false。清空后再保存，服务商和基址都是 null。空白基址会清掉已存地址，前后空格会被去掉，服务商和提示模板不动。截图在 `linux-ai-detect/typed.png`、`found.png`、`notice.png`、`saved.png`、`cleared-field.png`。测完把 Replay 的 `settings_json` 写回 `{"prompt_templates":{}}`，并停掉本机桩。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。没有回复 Bugbot。

## 第五百零六步 · 过期的钥匙串查询不能写回当前服务商

场景：Bugbot 在 `8fee3b7` 上指出 `refresh_key_status` 回来时不看当前选择。较慢的上一次查询，或清除开始之前发出的查询，会把 `ai_has_key` 和占位符写到另一个服务商上，或者在清除成功后又把 Clear 按钮放回来。查询本身不占用保存中的状态，所以页面仍可换服务商。

结果：每次查询和每次清除都把代号加一。结果只在代号仍是这一次、并且当前选择仍是被查询的云服务商时写回。换到 Ollama、未配置或另一个云服务商会先清掉 Clear 按钮和保留占位符。清除完成后若选择已经换过，不再改界面，关闭请求仍按这次清除是否成功处理。单测覆盖同一次命中、较新代号、另一个云服务商、Ollama 和未配置。没有在桌面改回放档案，也没有回复 Bugbot。

## 第五百零七步 · 离线开关可以保存再清掉

场景：AI provider 页上的 Offline mode 之前只在单测里跟着服务商一起写入，桌面没有单独点过。Linux 上打开 Settings → AI provider，滚到这个开关，勾上后点 Save。没有改主服务商，没有点 Add fallback，也没有输入密钥。然后再取消勾选并保存。

结果：勾上后圆点变成蓝色，档案里 `ai_offline` 是 true，`ai_provider` 仍是 null。取消勾选后圆点是空的，再保存 `ai_offline` 是 false，服务商仍是空。截图在 `linux-ai-offline/checked.png`、`saved.png`、`cleared.png`。测完把 Replay 的 `settings_json` 写回 `{"prompt_templates":{}}`。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。没有回复 Bugbot。

## 第五百零八步 · 设置页显示当前仓库的 AI 规则

场景：原版 AI provider 页在仓库有 `.gitwave/AI.md` 时，在顶部说明这些规则会附加到每个提示词，并给出字符数。GPUI 之前不读这个文件。Linux 上给回放仓库临时写了 `Replay rules stay local.`，打开 Settings → AI provider。没有点保存，也没有改服务商。

结果：说明是 Per-repo AI rules active — .gitwave/AI.md (24 chars) is appended to every AI prompt for the active repo。空白内容不显示。读取规则失败不会挡住服务商设置。截图在 `linux-ai-rules/notice.png`。当时侧栏是 4 changed，因为这个未跟踪目录还在。测完删掉 `.gitwave/`，状态回到 `A .gitmodules`、`A vendor/replay`、`?? .gitattributes`。档案仍是 `{"prompt_templates":{}}`。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。没有回复 Bugbot。

## 第五百零九步 · 可以按仓库强制离线 AI，再改回继承

场景：原版 General 里可以对当前仓库单独要求离线 AI，写入仓库的 `settings_override_json`，不改工作区档案。GPUI 之前没有这个入口。Linux 上打开 Settings → General，当前仓库是 seed。点 Require offline AI。没有点 Check for updates。然后再点 Use workspace setting。

结果：强制之后覆盖是 `ai_offline: true`，下面写 Effective policy: offline AI only。工作区 `settings_json` 仍是 `{"prompt_templates":{}}`。改回继承后，覆盖列是 NULL，策略回到 Effective policy: workspace provider settings。工作区已经离线，或仓库被强制离线，生效策略都是仅离线。截图在 `linux-repo-offline/inherit.png`、`forced.png`、`cleared.png`。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十步 · 命令面板快捷键可以改，旧键不再打开

场景：原版 General 可以选择命令面板快捷键，三个值是 `Mod+K`、`Mod+Shift+K`、`Mod+Alt+K`，存在 `gitwave.palette-shortcut`。GPUI 启动时会读这个值，但设置里不能改，而且后加的键位不会取消原来的键。Linux 上打开 Settings → General，点 Ctrl+Shift+K。关掉设置后按 Ctrl+K，再按 Ctrl+Shift+K。然后点回 Ctrl+K，关掉设置后再按 Ctrl+K。没有点 Check for updates，没有在面板里按 Enter。

结果：点 Ctrl+Shift+K 后这一行写成 `Mod+Shift+K`，按钮高亮换到 Ctrl+Shift+K。Ctrl+K 不再打开面板，Ctrl+Shift+K 打开。点回 Ctrl+K 后档案是 `Mod+K`，Ctrl+K 又能打开面板。旧键用 Unbind 卸掉，没有清掉整张键位表。未知值仍回到 `Mod+K`。测完删掉 `gitwave.palette-shortcut`。截图在 `linux-palette-shortcut/shift.png`、`old-key.png`、`new-key.png`、`restored.png`、`default-key.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十一步 · 界面语言和 AI 语言可以立刻切换

场景：原版 General 里可以改界面语言和 AI 回复语言，改完当前进程就生效。GPUI 以前只在启动时读一次，文案目录也只装载第一次用到的语言。Linux 上打开 Settings → General，点中文。关掉设置看菜单和侧栏。再打开设置，点 AI 语言的日本語，然后点回 English。界面语言也点回 English。没有点 Check for updates。

结果：点中文后 `gitwave.language` 是 `zh-CN`。设置标题变成设置，侧栏这一项变成通用，菜单栏变成文件，历史末尾写成已到历史末尾。点日本語后 `gitwave.aiLanguage` 是 `ja`，按钮高亮换过去，界面仍是中文。点回 English 后 AI 语言是 `en`，界面语言也是 `en`，设置标题回到 Settings。未知的 AI 语言标记仍按英语。测完删掉这两行。截图在 `linux-language/chinese.png`、`menu.png`、`japanese.png`、`restored.png`。History 和 Changes 这两个标签，以及 “No commit selected”，仍是写死的英文。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十二步 · 历史页的标签和空白说明跟着界面语言走

场景：上一步切到中文后，历史页的 History、Changes、Search commits、Focus diff 和 “No commit selected” 还是英文。这些文案本来就在语言包里。Linux 上再把界面点成中文，看历史页，然后点回 English。没有点搜索，没有点 Check for updates。

结果：中文下标签是历史和变更，右上角是搜索 commit 和专注 diff，空白详情是未选择提交，说明是点击历史图中的提交即可查看其 diff。点回 English 后这些都回到原来的英文。按钮的元素编号仍是 History 和 Changes，不随文案改变。搜索对话框的标题也改用同一句文案，这次没有点开。测完删掉 `gitwave.language`。截图在 `linux-history-chrome/chinese.png` 和 `english.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十三步 · 设置里的主题和调色板立刻作用到当前窗口

场景：原版 Settings → Appearance 可以马上切换 Light / Dark / System 和 Native Blue / Tide Studio。GPUI 以前把 `gitwave-theme` 和 `gitwave-palette` 只在启动时读一次。Linux 上打开 Settings → Appearance，点 Dark，再点 Tide Studio，然后点回 Native Blue 和 System。没有点 Check for updates。

结果：点 Dark 后档案是 `gitwave-theme=dark`，窗口马上变深，提交列表从 rgb(154, 154, 154) 变成 rgb(26, 26, 28)。再点 Tide Studio 后档案加上 `gitwave-palette=tide`，选中色变成青色，列表变成 rgb(15, 19, 23)。点回 Native Blue 后调色板是 `native-blue`，点 System 后主题是 `system`，列表回到 rgb(154, 154, 154)。测完删掉这两行。截图在 `linux-appearance/dark.png`、`tide.png` 和 `restored.png`。字体和 Working Copy 比例仍只在启动时读取，这次没有改。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十四步 · 界面语言写入档案，并按位置换掉 macOS 菜单

场景：Bugbot 指出两处。点已经高亮的界面语言时，如果高亮来自系统语言而 `gitwave.language` 还没写，这次点击不会保存，换一台系统语言不同的机器就丢了。macOS 菜单在换语言后不重建，之后按翻译过的标题去找 Workspace、Repository、Branch，找不到就再加一份。Linux 上系统语言是英语，打开 Settings，English 已经高亮且档案是空的，再点一次 English。没有点 Check for updates。

结果：点下去后档案写成 `gitwave.language=en`，测完删掉这一行。界面没有变化，因为本来就是英语。macOS 菜单栏在这台机器上不存在，替换逻辑用单元测试锁住：旧的 Workspace、Repository、Branch 以及多出来的一份 Workspace，换成中文标题后仍是应用菜单后面的三格。应用菜单里已有的 Settings、About、Check for Updates 会改标题，不再因为动作已经存在就留着旧文案。语言真正变化时会让下一次窗口绘制重建这套菜单。截图在 `linux-language/current-english.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十五步 · 从深色切回浅色时 Kit 模式也回到 Light

场景：Bugbot 指出切到 Dark 会把 GPUI Kit 的 `ThemeMode` 设成 Dark，再点 Light 或 System（系统是浅色）只改了工作台颜色，Kit 模式仍停在 Dark。Linux 上打开 Appearance，点 Dark，再点 System。没有点 Check for updates。

结果：Dark 时提交列表是 rgb(26, 26, 28)，侧栏是 rgb(24, 24, 25)，档案是 `gitwave-theme=dark`。点 System 后列表回到 rgb(154, 154, 154)，侧栏回到 rgb(146, 146, 147)，设置对话框和后面的工作台都是浅色，档案是 `system`。测完删掉这一行。Kit 模式现在按当前主题显式写成 Light 或 Dark，不再只在深色时写入。截图在 `linux-appearance/kit-dark.png` 和 `back-to-light.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十六步 · 设置里的界面字号和等宽字体立刻生效

场景：原版 Appearance 可以改 UI 字体、字号和等宽字体，空着就回到默认。GPUI 以前只在启动时读这些档案。Linux 上打开 Settings → Appearance，在 Size 里键入 20 并回车，再清空。然后在 Mono font 里键入 `noto sans` 并回车，再清空。没有点 Check for updates。

结果：字号 20 写入 `gitwave-font-sans-size`，窗口文字变高，History 标签的字形从大约 6px 变成 8px。清空后这一行消失，输入框回到占位的 16，字形也回到原来的高度。等宽字体写入 `gitwave-font-mono=noto sans`，清空后这一行也消失。空字号和非法字体不会留下档案。等宽字号这次没有单独的输入框，diff 和 blame 仍用各自原来的行高。截图在 `linux-fonts/before.png`、`size-20.png` 和 `cleared.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十七步 · 等宽字号按 12px 基准立刻缩放

场景：原版等宽字号默认 12，范围 10–20，按 `size/12` 缩放带有等宽字号的文字。GPUI 把字体名和字号排在同一行，避免字号框被对话框裁掉。Linux 上打开 Settings → Appearance，在 Mono font 右侧的 Size 里键入 20 并回车，关掉对话框，再打开并清空。没有点 Check for updates。

结果：`gitwave-font-mono-size=20`。History 短 SHA 的字形从 6px 变成 10px，正好是 20/12。清空后这一行消失，字形回到 6px。界面字号那一行没有被改到。截图在 `linux-fonts/mono-size-field.png`、`mono-size-20.png` 和 `mono-size-cleared.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有回复 Bugbot。

## 第五百一十八步 · 清空的字体不会被旧的 WebView 导出写回

场景：空的字体或字号会删掉 `appearance` 里的那一行。下次启动仍会读 `webview-preferences.json`，缺的键会被当成从没设置过，再把导出里的旧值抄回来。

结果：清空时把键记进 `appearance_cleared`。同一份导出再导入，已清空的 `gitwave-font-sans-size` 仍是空的，没清过的 `gitwave-font-mono` 留在原来的值。关掉数据库再打开，导入仍然不写回。从没设置过的 `gitwave-font-sans` 仍会补上。之后重新写入 14，清空标记被删掉，再导入也不会覆盖 14。单测 `a_cleared_font_is_not_restored_from_the_webview_export` 通过。没有点 Check for updates，没有改回放仓库，也没有回复 Bugbot。

## 第五百一十九步 · 命令面板可以 Ask AI，没有提供商时只报错

场景：原版命令面板在查询不为空时可以 Ask AI。模型只提议白名单动作；创建分支、切换分支、建标签、贮藏和获取要再点确认才执行。Linux 上按 Ctrl+K，键入 `explain seed`，点 Ask AI。没有配置提供商，也没有点确认。

结果：查询旁出现 Ask AI。点下去之后，红色文字是 No AI provider is configured for this workspace。没有意图卡片，所以没有点 Run 或 Confirm。截图在 `linux-palette/ask-ready.png` 和 `ask-no-provider.png`。需要确认的动作在没点确认时不会执行，单测 `a_mutating_palette_action_does_not_run_until_it_is_confirmed` 通过。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`，状态仍是原来的三行。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十步 · 等宽字号变大时，行高和短 SHA 列一起变宽

场景：字号按 20/12 放大后，blame 行仍是 20px、短 SHA 列仍是 72px；逐行暂存的行仍是 16px，文字和行盒已经放大；冲突预览的字号放大了，行高仍是 16px。历史列表的短 SHA 列是固定的 4rem，20 号等宽字会把 `eaeb70e` 折成两行。

结果：blame 的行高、行盒和 SHA、作者、行号列都改走 `mono_px`。逐行暂存的行高改成和行盒同一个 `mono_px(16)`。冲突预览的行高也改成 `mono_px(16)`。历史短 SHA 列宽改成 `mono_px(4)` rem，并且不换行。Linux 上把 `gitwave-font-mono-size` 设成 20 再启动，`1f49f4e` 和 `eaeb70e` 各占一行。测完删掉这一行。截图在 `linux-fonts/sha-wrapped.png` 和 `sha-one-line.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，状态仍是原来的三行。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十一步 · 历史搜索定位到 seed

场景：工具栏 Search commits 打开搜索框。原版的占位、进度、空结果、继续搜索和重试都在文案表里，GPUI 这几句写死了英文。

结果：这几句改走 `workbench`、`palette` 和 `common`。Linux 上点开搜索，占位是 Commit message, author or SHA。键入 seed 后列出 `eaeb70e seed`，下面是 Searched 2 of 2 commits。点这一行后对话框关掉，历史选中 seed，详情是 README.md 里的一行 seed。没有按 Enter。截图在 `linux-history-search/open.png`、`seed.png` 和 `located.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，状态仍是原来的三行。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十二步 · 工作副本比例接到 Changes 分割条

场景：`gitwave.workingCopy.ratio` 原来只给未挂载的 WorkingCopyModal 用，夹在 25 到 65，默认 40。GPUI 的 Changes 已经有文件列表和差异的分割条，键是 `gitwave.split.changes-files`，范围 28 到 58，默认 36。两条不是同一个键。

结果：没有保存过 `changes-files` 时，这条分割读工作副本比例，并夹进 28 到 58。已经保存的分割优先。拖动这条分割时，比例写回 `gitwave.workingCopy.ratio`。没有把旧弹层搬回来。导入 90 会存成 65，分割显示 58。单元测试 `working_copy_ratio_sizes_the_changes_split_until_that_split_is_saved` 和导入测试覆盖这条规则。Linux 上把比例写成 50 再打开 Changes，侧栏右缘在 x=231，分割线在 x=713，左右各 481px。没有拖。测完删掉这一行，splits 表仍是空的。截图在 `linux-working-copy/ratio-50.png`。工作区档案仍是 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。回放仓库 HEAD 仍是 `eaeb70e`，状态仍是原来的三行。没有点 Stage、Unstage、Generate 或 Commit，没有点 Check for updates，没有回复 Bugbot。

## 第五百二十三步 · 回环 Ollama 上生成说明、解释提交、Ask AI

场景：Generate 已经走进程里的 Tokio。Explain 把 `explain_commit` 放在 GPUI worker 上，这个 worker 没有 Tokio reactor，点下去会 panic。Ask AI 已经走 Tokio，但之前只证过没有提供商时的错误。回放仓库的 origin 是 `/tmp/gw-fetch-origin`，不是 github.com。

结果：Explain 改成和 Generate 一样用 `native_runtime`。Linux 上起一个只听 `127.0.0.1:8765` 的替身，工作区临时写成 ollama、模型 replay、这个地址。Generate 把提交框写成 `test: record the replay submodule`，没有点 Commit。Explain 对话框写着 Replay explain: seed adds README.，下面是 Generated by ollama.。Ask AI 对 show seed 给出 Locate commit in history，说明是 Show the seed commit.，参数是 `eaeb70e3c5248fdd876fa3b3c60d60080ecad717`，按钮是 Run。没有点 Run，也没有按 Enter。测完把工作区档案改回 `{"prompt_templates":{}}`，仓库覆盖仍是 NULL。截图在 `linux-ai-live/generate.png`、`explain.png` 和 `ask.png`。回放仓库 HEAD 仍是 `eaeb70e`，状态仍是原来的三行。没有把 origin 改成 github.com，所以没有点 Create on GitHub。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十四步 · github.com 的 origin 能核对 PR 目标

场景：回放仓库的 origin 是本地路径，Review 会拒绝。另建 `/tmp/gw-gh-repo`，分支 `feature-proof`，`origin/main` 只是本地引用，origin URL 是 `https://github.com/Yangshifu1024/GitWave.git`。把它临时设成预览工作区的当前仓库。Linux 上点 Branch → PR，再点 Review GitHub PR。没有点 Create on GitHub，没有调用 `gh`，也没有 fetch。

结果：核对只读本地 remote。对话框写出 `Yangshifu1024/GitWave · feature-proof (76265c7) → main`，基线框是 main，下面出现 Create on GitHub。标题是空的，没有点这个按钮。生成仍提示没有 AI 服务商。Escape 关掉对话框。测完删掉这个仓库和 `repo-gh-proof` 行，当前仓库改回 `repo-replay`。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-pr-target/menu.png`、`dialog.png` 和 `reviewed.png`。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十五步 · 假 gh 上点 Create on GitHub

场景：另建 `/tmp/gw-gh-repo`，分支 `feature-proof`，origin URL 是 `https://github.com/Yangshifu1024/GitWave.git`。PATH 最前面是只记录参数的假 `gh`，不调用本机真正的 `gh`。Linux 上点 Branch → PR，点 Review GitHub PR，在标题框键入 `proof title`，没有按 Enter，再点 Create on GitHub。

结果：标题框写成 `proof title`，Create 变成实心。假 `gh` 先收到 `api --hostname github.com repos/Yangshifu1024/GitWave/git/ref/heads/feature-proof`，再收到 POST `repos/Yangshifu1024/GitWave/pulls`，正文是 `{"head":"feature-proof","base":"main","title":"proof title","body":""}`。对话框换成 `https://github.com/Yangshifu1024/GitWave/pull/4242`。核对行是 `Yangshifu1024/GitWave · feature-proof (5cd044b) → main`。生成仍提示没有 AI 服务商。Escape 关掉对话框。测完删掉这个仓库和 `repo-gh-proof`。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-pr-target/titled.png` 和 `created.png`。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十六步 · 导出当前工作区

场景：Linux 上点 Workspace → Export。路径框预填 `Replay.gitwave-workspace.json`。全选后改成 `/tmp/gw-ws-export/Replay.gitwave-workspace.json`，没有按 Enter，再点实心的 Export。没有点 Import、Rename、Delete 或 New。

结果：对话框关掉。状态栏写成 `Workspace exported to /tmp/gw-ws-export/Replay.gitwave-workspace.json`。文件是版本 1，名称 Replay，仓库路径是 `/tmp/gw-wt-repo` 和 `/tmp/gw-wt-out/linked`。测完删掉这个文件。档案仍是 `ws-replay` 和原来的两行仓库，设置仍是 `{"prompt_templates":{}}`。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-workspace-export/dialog.png`、`typed.png` 和 `done.png`。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十七步 · 导入工作区后再删掉它

场景：另建临时仓库 `/tmp/gw-import-repo`，传输文件写名称 `import-proof` 和这一条路径。Linux 上点 Workspace → Import，键入这个文件的路径，没有按 Enter，点实心 Import。切过去之后点 Workspace → Delete。确认框标题是 `Delete "import-proof"?`。点红色 Delete。没有点 Rename 或 New，也没有删 Replay。

结果：状态栏写成 `Workspace "import-proof" imported`。标签换成 import-proof，历史只有 `import proof`，短哈希 `b3ae715`。档案里多了工作区 `ws-18ed1d30b4bb84bb` 和仓库行 `/tmp/gw-import-repo`。确认后这两行消失，画面变成 No workspace selected。这和原版删掉当前工作区后 `selectWorkspace(null)` 一样，不会自动选回 Replay。Replay 那一行还在，设置仍是 `{"prompt_templates":{}}`，`last_active_repo_id` 仍是 `repo-replay`。测完删掉临时仓库和传输文件，把工作区选择写回 `ws-replay`。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-workspace-import/dialog.png`、`typed.png`、`imported.png`、`delete.png` 和 `deleted.png`。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十八步 · 新建工作区并改名

场景：Linux 上点 Workspace → New。标题是 New Workspace，名称框是占位符 Workspace name，Create 是浅色。键入 `newproof`，没有按 Enter，点实心 Create。再点 Workspace → Rename。标题是 `Rename "newproof"`，框里是 `newproof`。全选后改成 `renamedproof`，点 Save。确认框标题是 `Delete "renamedproof"?`。点红色 Delete。没有改 Replay 的名字。

结果：创建后标签是 newproof，中间是 No repository selected，档案里同一条 id 的名字后来变成 `renamedproof`，没有第二条新工作区。Replay 的名字、设置和 `last_active_repo_id` 没变。删掉 `renamedproof` 后档案只剩 Replay。画面在删掉当前工作区后仍是未选择，和上一步一样。测完把工作区选择写回 `ws-replay`。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-workspace-new/dialog.png`、`typed.png`、`created.png`、`rename.png` 和 `delete.png`。没有点 Check for updates，没有回复 Bugbot。

## 第五百二十九步 · 拖动工作副本比例

场景：Linux 上打开 Changes。文件列表和右侧差异之间的分隔停在默认位置。按住这条分隔向右拖。没有点 Stage、Unstage、Generate 或 Commit。

结果：分隔从 x 578 移到 x 715。`splits` 的 `changes-files` 和 `appearance` 的 `gitwave.workingCopy.ratio` 都写成 `50.207745`。测完删掉这两行。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-working-copy/drag-before.png` 和 `drag-after.png`。没有点 Check for updates，没有回复 Bugbot。

## 第五百三十步 · 工作区菜单列出全部并切回

场景：Linux 上新建 `switchproof`。点标题栏的工作区菜单。菜单里同时有 `switchproof`（带勾）和 Replay。点 Replay。历史出现 seed 后，再点回 `switchproof`。确认框是 `Delete "switchproof"?`。点红色 Delete。菜单里还剩 Replay，再点它。

结果：滚动的弹性列以前只画出第一项，第二项点不到。菜单按行数撑开后，点 Replay 把选择写回 `ws-replay`，历史是 seed 和 `eaeb70e`。点回 `switchproof` 后删掉它，档案只剩 Replay。未选择时再点菜单里的 Replay，历史又回到 seed。Replay 的名字、设置和 `last_active_repo_id` 没变。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-workspace-switch/list.png`、`replay.png`、`delete.png` 和 `restored.png`。没有点 Check for updates，没有回复 Bugbot。

## 第五百三十一步 · 认证失败对话框点取消

场景：Linux 上给回放仓库临时加上远程 `auth-proof`，地址是 `http://127.0.0.1:8766/repo.git`。本机服务对任何请求返回 401。展开 Remotes，右键 `auth-proof`，点 Fetch。

结果：对话框标题是 Authentication required，说明写着 The remote 'auth-proof' requires authentication。用户名和访问令牌都空着。没有输入，没有点 Save and retry。点 Cancel 后对话框关闭，状态栏写 Cancelled。然后删掉 `auth-proof`。origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。Replay 的名字和设置没变。截图在 `linux-fetch-auth/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十二步 · 工作区菜单按行数收高

场景：Linux 上新建 `switchproof`，打开工作区菜单。菜单里同时有 `switchproof`（带勾）和 Replay。点 Replay，再点回 `switchproof`，然后删掉它，再点剩下的 Replay。

结果：高度按标题 31、每行 38、留白和边框 46 计算。两个名字的卡片贴着 Replay 结束，不再在下面留出空档。点 Replay 后历史是 seed，选择是 `ws-replay`。删掉 `switchproof` 后再点 Replay，历史又回到 seed。十五行在 800 像素高的窗口里仍放得下，十九行才需要滚动。Replay 的名字和设置没变。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`，HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-workspace-switch/fitted.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十三步 · 脏工作副本切换前取消

场景：Linux 上右键本地分支 `recovery-eaeb70e`，点 Checkout。工作副本里有已暂存的 `.gitmodules`、`vendor/replay` 和未跟踪的 `.gitattributes`。

结果：对话框标题是 Switch to recovery-eaeb70e?，说明写着 Working copy has 3 uncommitted files。按钮是 Cancel、红色 Discard 和蓝色 Stash & switch。只点了 Cancel。对话框关闭后仍停在 main，HEAD 仍是 `eaeb70e`，状态仍是原来的三行，没有新的 stash。回放仓库 origin 仍是 `/tmp/gw-fetch-origin`。截图在 `linux-dirty-switch/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十四步 · 编辑 origin 后取消

场景：Linux 上展开 Remotes，右键 origin，点 Edit。

结果：对话框标题是 Edit remote "origin"。名称框是 origin，获取地址是 `/tmp/gw-fetch-origin`，推送地址是空的占位。没有改字，没有点 Save，只点了 Cancel。对话框关闭后，origin 的获取和推送地址仍是 `/tmp/gw-fetch-origin`。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-remote-edit/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十五步 · 推送确认点取消

场景：Linux 上右键本地分支 `recovery-eaeb70e`，点 Push to 'origin'。

结果：对话框标题是 Push，说明是 Push local branch "recovery-eaeb70e" to "origin"?。只点了 Cancel，没有点蓝色 Push。对话框关闭后仍停在 main。HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行。截图在 `linux-push-cancel/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十六步 · 删除分支确认点取消

场景：Linux 上右键本地分支 `recovery-eaeb70e`，点 Delete。

结果：对话框标题是 Delete Branch，说明是 Delete local branch from your repository。分支名是 recovery-eaeb70e。Also delete corresponding remote branch 没有勾上。只点了 Cancel，没有点红色 Delete。对话框关闭后，本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-delete-cancel/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十七步 · 合并确认点取消

场景：Linux 上右键本地分支 `recovery-eaeb70e`，点 Merge into current。

结果：对话框标题是 Merge branch，说明是 Merge recovery-eaeb70e into main.。来源是 recovery-eaeb70e，目标是 main，选项是 Auto — fast-forward when possible。下面写着 Already up to date，Merge 是浅色。只点了 Cancel，没有点 Merge。对话框关掉后没有 `.git/MERGE_HEAD`。HEAD 仍是 `eaeb70e`，本地分支仍是三条，状态仍是原来的三行。截图在 `linux-merge-cancel/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十八步 · 重命名确认点取消

场景：Linux 上右键本地分支 `recovery-eaeb70e`，点 Rename。

结果：对话框标题是 Rename Branch。名称框仍是 recovery-eaeb70e，没有改字，Rename 是浅色。只点了 Cancel，没有点 Rename。对话框关掉后，本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-rename-cancel/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百三十九步 · 跟踪确认点取消

场景：Linux 上右键本地分支 `recovery-eaeb70e`，点 Tracking。

结果：对话框标题是 Tracking — recovery-eaeb70e。说明是 Current upstream: No upstream. Pick the remote branch this branch should track. 下拉框停在 No upstream。只点了 Cancel，没有点蓝色 Set tracking。对话框关掉后，`git branch -vv` 里 main、recovery-eaeb70e、replay-wt 都没有上游。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-tracking-cancel/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十步 · 丢弃未跟踪文件时点取消

场景：Linux 上打开 Changes，右键未暂存的 `.gitattributes`，点 Discard changes。

结果：对话框标题是 Discard changes in ".gitattributes"?。说明是 ".gitattributes" is not tracked by git — discarding deletes the file from disk permanently. 只点了 Cancel，没有点红色 Delete file。对话框关掉后，这一行仍在 Unstaged，文件仍是 0 字节，没有新建 `.gitignore`。已暂存的 `.gitmodules` 和 `vendor/replay` 还在。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-discard-cancel/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十一步 · 复制分支名

场景：Linux 上右键本地分支 `recovery-eaeb70e`，点 Copy Branch Name。

结果：菜单关掉，状态栏写 Copied to clipboard。同一块 X 剪贴板读出来是 `recovery-eaeb70e`。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-copy-branch/copied.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十二步 · 检出另一条提交前取消

场景：Linux 上右键历史里的 fetch-replay，点 Checkout Commit。

结果：对话框标题是 Switch to 1f49f4e?。说明是 Working copy has 3 uncommitted files. Discard them, or stash, switch, and re-apply the stash on the new branch. 按钮是 Cancel、红色 Discard 和蓝色 Stash & switch。只点了 Cancel。对话框关掉后侧栏 main 仍标着 HEAD。`git rev-parse --abbrev-ref HEAD` 是 main，HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，`git stash list` 是空的，状态仍是原来的三行。截图在 `linux-checkout-commit/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十三步 · 重置到另一条提交前取消

场景：Linux 上右键历史里的 fetch-replay，点 Reset 'main' to Here。

结果：对话框标题是 Reset "main" to 1f49f4e?。说明是 Hard reset: the branch moves and uncommitted changes are discarded. This cannot be undone automatically — the reflog keeps a record. 只点了 Cancel，没有点红色 Reset — discard changes。对话框关掉后侧栏 main 仍标着 HEAD。分支仍是 main，HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，状态仍是原来的三行。截图在 `linux-reset-other/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十四步 · 拣选另一条提交前取消

场景：Linux 上右键历史里的 fetch-replay，点 Cherry-pick Commit。

结果：对话框标题是 Cherry-pick 1f49f4e?。说明是 Applies "fetch-replay" onto the current branch as a new commit (original author preserved). The working copy must be clean. 只点了 Cancel，没有点蓝色 Cherry-pick。对话框关掉后侧栏 main 仍标着 HEAD。分支仍是 main，HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，状态仍是原来的三行。截图在 `linux-cherry-other/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十五步 · 还原另一条提交前取消

场景：Linux 上右键历史里的 fetch-replay，点 Revert Commit。

结果：对话框标题是 Revert 1f49f4e?。说明是 Creates a commit that undoes "fetch-replay" on the current branch. The working copy must be clean. 只点了 Cancel，没有点红色 Revert。对话框关掉后侧栏 main 仍标着 HEAD。分支仍是 main，HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，状态仍是原来的三行。截图在 `linux-revert-other/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十六步 · 复制另一条提交的完整号

场景：Linux 上右键历史里的 fetch-replay，点 Copy Commit SHA。

结果：菜单关掉，状态栏写 Copied to clipboard。同一块 X 剪贴板读出来是 `1f49f4e7fa2fa6b51d136da1f5c33b8a3f2f80eb`，和 `git rev-parse origin/main` 相同。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，状态仍是原来的三行。截图在 `linux-copy-sha-other/copied.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十七步 · 复制另一条提交的说明

场景：Linux 上右键历史里的 fetch-replay，点 Copy Commit Info。

结果：菜单关掉，状态栏写 Copied to clipboard。同一块 X 剪贴板是五行：`1f49f4e7fa2fa6b51d136da1f5c33b8a3f2f80eb`、`Author: Replay`、`Date: 11/30/2026, 7:36:26 PM`、空行、`fetch-replay`。主题后面没有换行。`git log -1 --format=%aI origin/main` 是 `2026-11-30T19:36:26+00:00`，对上这个时间。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，reflog 仍停在 `eaeb70e`，状态仍是原来的三行。截图在 `linux-copy-info-other/copied.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十八步 · 从另一条提交新建分支后取消

场景：Linux 上右键历史里的 fetch-replay，点 New Branch。

结果：对话框标题是 New branch from "1f49f4e"。说明是 Creates a local branch at this tip; the current branch stays checked out. 名称框是空的，占位符是 feature/my-branch，Create 是浅色。没有输入名字，只点了 Cancel，没有点 Create。对话框关掉后，本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-new-branch-other/dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百四十九步 · 从另一条提交打开标签后关闭

场景：Linux 上右键历史里的 fetch-replay，点 New Tag。

结果：对话框标题是 Tags on 1f49f4e。上面写着 No tags on this commit。名称框是空的，占位符是 tag name (e.g. v1.2.0)。Create tag 是浅色。只点了 Close，没有输入名字，也没有点 Create tag。对话框关掉后 `git tag` 仍是空的。本地分支仍是三条。HEAD 仍是 `eaeb70e`，状态仍是原来的三行。截图在 `linux-new-tag-other/dialog.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十步 · 取消删除远端分支

场景：Linux 上右键历史里 fetch-replay 这一行的 origin/main 标记，点红色的 Delete Remote Br…。

结果：菜单标题是 origin/main，下面是 Checkout、红色的 Delete Remote Br…、Copy Branch Name。点删除后对话框标题是 Delete Remote Branch。说明是 Delete remote branch "origin/main" from the remote. Local branches are not affected。红色按钮是 Delete。只点了左边的 Cancel。对话框关掉后图上仍有 origin/main。`git rev-parse origin/main` 仍是 `1f49f4e`，地址仍是 `/tmp/gw-fetch-origin`。本地分支仍是三条。HEAD 仍是 `eaeb70e`，reflog 仍是这一条，状态仍是原来的三行，stash 是空的。截图在 `linux-remote-delete/dialog.png` 和 `cancelled.png`。没有点 Checkout，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十一步 · 检出当前远端分支没有切换

场景：Linux 上右键历史里 fetch-replay 这一行的 origin/main 标记，点 Checkout。

结果：菜单标题是 origin/main，下面是 Checkout、红色的 Delete Remote Br…、Copy Branch Name。点 Checkout 后菜单关掉，没有出现 Switch to main?，也没有红色 Discard 或蓝色 Stash & switch，状态栏没有错误。本地 main 已经是当前分支，检出 origin/main 不会把 main 移到 `1f49f4e`。`git symbolic-ref --short HEAD` 仍是 main，HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的，`git tag` 仍是空的。截图在 `linux-remote-checkout/menu.png` 和 `after.png`。没有点 Delete，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十二步 · 预览另一条提交的解释提示

场景：Linux 上点历史里的 fetch-replay，再点标题上的 Preview prompt。

结果：对话框标题是 Preview prompt。说明是 Prepared on this device. Your provider receives the two messages shown below。系统消息写着解释提交，并有 Always respond in English。用户消息是 Commit message: fetch-replay，Changed files: (none)，Diff 下面是空的。只有 Cancel，没有发送按钮。按 Escape 后对话框关掉，详情仍是 fetch-replay，变更文件是 0。HEAD 仍是 main 的 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的，`git tag` 仍是空的。截图在 `linux-explain-other/dialog.png` 和 `closed.png`。没有点 Explain，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十三步 · 解释另一条提交时没有服务商

场景：Linux 上点历史里的 fetch-replay，再点标题上的 Explain。

结果：对话框标题是 Explain: fetch-replay。说明是 What this commit changed, in plain language. AI advice only — nothing is applied。红字是 No AI provider is configured for this workspace。下面是 Regenerate、浅色的 Copy 和 Cancel。没有点 Regenerate，也没有点 Copy。按 Escape 后对话框关掉，详情仍是 fetch-replay，变更文件是 0。工作区设置仍是 `{"prompt_templates":{}}`。HEAD 仍是 main 的 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的，`git tag` 仍是空的。截图在 `linux-explain-fetch/dialog.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十四步 · 从更多操作打开另一条提交的标签后关闭

场景：Linux 上点历史里的 fetch-replay，点 More actions，再点 Tag。

结果：菜单三项是 Tag、Cherry-pick、Revert。点 Tag 后对话框标题是 Tags on 1f49f4e。上面写着 No tags on this commit。名称框是空的，占位符是 tag name (e.g. v1.2.0)。Create tag 是浅色。只点了 Close，没有输入名字，也没有点 Create tag。对话框关掉后详情仍是 fetch-replay，变更文件是 0。`git tag` 仍是空的。本地分支仍是三条。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。截图在 `linux-more-fetch/menu.png`、`dialog.png` 和 `closed.png`。没有点 Cherry-pick，没有点 Revert，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十五步 · 从更多操作取消拣选另一条提交

场景：Linux 上点历史里的 fetch-replay，点 More actions，再点 Cherry-pick。

结果：对话框标题是 Cherry-pick 1f49f4e?。说明是 Applies "fetch-replay" onto the current branch as a new commit (original author preserved). The working copy must be clean。蓝色按钮是 Cherry-pick。只点了左边的 Cancel。对话框关掉后详情仍是 fetch-replay。`git log -1` 仍是 `eaeb70e seed`。`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的，`git tag` 仍是空的。截图在 `linux-cherry-more/dialog.png` 和 `cancelled.png`。没有点蓝色的 Cherry-pick，没有点 Revert，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十六步 · 从更多操作取消还原另一条提交

场景：Linux 上点历史里的 fetch-replay，点 More actions，再点 Revert。

结果：对话框标题是 Revert 1f49f4e?。说明是 Creates a commit that undoes "fetch-replay" on the current branch. The working copy must be clean。红色按钮是 Revert。只点了左边的 Cancel。对话框关掉后详情仍是 fetch-replay。没有 `REVERT_HEAD`。`git log -1` 仍是 `eaeb70e seed`。`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的，`git tag` 仍是空的。截图在 `linux-revert-more/dialog.png` 和 `cancelled.png`。没有点红色的 Revert，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十七步 · 取消把未跟踪文件加入忽略

场景：Linux 上打开 Changes，右键未暂存的 `.gitattributes`，点 Add to .gitignore…。

结果：菜单标题是 `.gitattributes`，下面是红色的 Discard changes… 和 Add to .gitignore…。对话框标题是 Add to .gitignore。说明是 Appends the chosen pattern to the repo-root .gitignore (shared with collaborators). The file stays on disk but leaves the change list if untracked。范围只有 File path `.gitattributes`，已经选中。蓝色按钮是 Add。只点了左边的 Cancel。对话框关掉后这一行仍在 Unstaged。没有 `.gitignore`。`.gitattributes` 仍是 0 字节。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。截图在 `linux-ignore-cancel/menu.png`、`dialog.png` 和 `cancelled.png`。没有点 Stage All、Unstage All 或 Edit .gitignore，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十八步 · 打开忽略规则编辑器后取消

场景：Linux 上打开 Changes，点 Edit .gitignore。

结果：对话框标题是 Edit .gitignore。说明是 One pattern per line, relative to the repository root。编辑区是空的，没有已有规则。蓝色按钮是 Save。只点了 Cancel，没有输入，也没有点 Save。对话框关掉后 `.gitattributes` 仍在 Unstaged。没有 `.gitignore`。文件仍是 0 字节。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。截图在 `linux-gitignore-edit/dialog.png` 和 `cancelled.png`。没有点 Stage All 或 Unstage All，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百五十九步 · 取消未暂存的全部丢弃

场景：Linux 上打开 Changes，点 Unstaged 旁的 More，再点 Discard All。没有选中文件。

结果：菜单里 Discard All 是红色，下面的 Discard 是浅色。对话框标题是 Discard changes in ".gitattributes"?。说明是 ".gitattributes" is not tracked by git — discarding deletes the file from disk permanently. 只点了 Cancel，没有点红色 Delete file。对话框关掉后这一行仍在 Unstaged。没有 `.gitignore`。文件仍是 0 字节。已暂存的 `.gitmodules` 和 `vendor/replay` 还在。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。工作区设置仍是 `{"prompt_templates":{}}`。截图在 `linux-discard-all/menu.png`、`dialog.png` 和 `cancelled.png`。没有点 Stage All 或 Unstage All，没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十步 · 打开本次会话的操作记录后关闭

场景：Linux 上点底栏的 Operation history。这次预览刚启动，还没有执行获取或提交。

结果：对话框标题是 Operation history。正文是 No operations in this session。按 Escape 关掉，没有点关闭按钮。对话框消失后仍停在 History，图里是 fetch-replay 和 seed，没有选中提交。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。没有 `.gitignore`。工作区设置仍是 `{"prompt_templates":{}}`。截图在 `linux-operation-history/dialog.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十一步 · 从命令面板打开拉取后取消

场景：Linux 上按 Ctrl+K，在命令面板里键入 pull，按 Enter。

结果：面板只剩一行 Pull，旁边是蓝色的 Ask AI，下面写着 Searched 2 of 2 commits。拉取框标题是 Pull。说明是 Pull remote branches and merge them into your local branch。Remote 是 origin，Branch 是 origin/main，Into 是 main。Rebase instead of merge 和 Stash and reapply local changes 都没勾。只点了 Cancel，没有点蓝色的 Pull，也没有点 Ask AI。对话框关掉后仍停在 History，图里是 fetch-replay 和 seed。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-palette-pull/palette.png`、`dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十二步 · 从命令面板打开推送后取消

场景：Linux 上按 Ctrl+K，在命令面板里键入 push，按 Enter。

结果：面板只剩一行 Push，旁边是蓝色的 Ask AI，下面写着 Searched 2 of 2 commits。推送框标题是 Push。说明是 Push your local changes to remote repository。Remote 是 origin，Branch 是 main，To 是 origin/main。Push tags on this commit 是浅色且没勾，Force push 没勾。只点了 Cancel，没有点蓝色的 Push，也没有点 Ask AI。对话框关掉后仍停在 History，图里是 fetch-replay 和 seed。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-palette-push/palette.png`、`dialog.png` 和 `cancelled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十三步 · 从命令面板打开设置后关闭

场景：Linux 上按 Ctrl+K，在命令面板里键入 settings，按 Enter。

结果：面板只剩一行 Open settings，旁边是蓝色的 Ask AI，下面写着 Searched 2 of 2 commits。设置标题是 Settings，停在 General。界面语言是 English，AI 语言也是 English，自动刷新没勾。按 Escape 关掉，没有点语言，没有点自动刷新，也没有点 Check for updates 或 Ask AI。对话框消失后仍停在 History。工作区设置仍是 `{"prompt_templates":{}}`，外观档案是空的。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。reflog 仍是这一条，状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-palette-settings/palette.png`、`dialog.png` 和 `closed.png`。没有改仓库文件，没有回复 Bugbot。

## 第五百六十四步 · 从命令面板获取远端

场景：Linux 上按 Ctrl+K，在命令面板里键入 fetch，按 Enter。origin 已经指向 `/tmp/gw-fetch-origin`，`origin/main` 已是 `1f49f4e`。

结果：面板第一行是 Fetch from remote，下面的 Commits 里还有 `1f49f4e fetch-replay`。按 Enter 执行的是第一行。0.35 秒后的第一帧底栏已经是绿色的 Fetched，没有截到 Fetching…。历史仍是 fetch-replay 和 seed，没有选中提交，侧栏 main 仍标着 HEAD。没有点那条提交，也没有点 Ask AI。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-palette-fetch/palette.png`、`fetched.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十五步 · 从命令面板定位另一条提交

场景：Linux 上按 Ctrl+K，键入 fetch，按向下键，再按 Enter。

结果：面板第一行是 Fetch from remote，下面的 Commits 里是 `1f49f4e fetch-replay`。向下键之后灰色选中从第一行换到这条提交。按 Enter 后面板关掉。历史图里 fetch-replay 被选中。详情标题是 fetch-replay，短哈希 1f49f4e，作者 Replay，变更文件是 0，差异写着 No file changes in this commit。侧栏 main 仍标着 HEAD。底栏仍是 main，没有变成 Fetched。没有点 Ask AI，也没有点 Preview prompt 或 Explain。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-palette-locate/palette.png`、`selected.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十六步 · 从历史注释回到差异

场景：Linux 上点历史里的 seed，再点 README.md 差异工具栏的 Blame，然后点 Back to diff。

结果：选中 seed 后，变更文件是 README.md，差异是 +1 -0，新增行是 seed，工具栏右边是 Blame。点 Blame 后标题仍是 README.md，右边换成 Back to diff。注释一行是短提交号 eaeb70e、作者 Replay、行号 1、内容 seed。再点 Back to diff，差异回到 +1 -0 和绿色的 seed，Blame 按钮也回来了。没有点 Show diff，没有点 Explain，没有点 More actions。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。`git tag` 仍是空的。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-blame/diff.png`、`blame.png` 和 `returned.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十七步 · 把历史差异切成并排再切回单列

场景：Linux 上点历史里的 seed。README.md 的差异先是单列。点标题右侧的分栏图标，请求点 (1176, 497)，再点同一个图标。没有点 Blame，没有点 Explain，没有点 More actions。

结果：单列时绿色新增行从 x=520 铺起，seed 的文字在 x=525 到 550。点一次后左边只剩 `@@ -0,0 +1,1 @@`，绿色从 x=868 铺起，seed 的文字在 x=891 到 916。再点一次，绿色又从 x=520 铺起，文字回到 x=525。标题仍是 README.md，+1 -0。HEAD 仍是 `eaeb70e`，`origin/main` 仍是 `1f49f4e`。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-split/unified.png`、`split.png` 和 `unified-again.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十八步 · 选中提交类型 feat，没有提交

场景：Linux 上点 Changes，再点 Commit type (optional)。列表打开后点 feat。没有点 Commit、Amend、Generate、Stage All 或 Unstage All。

结果：列表向上展开。第一行是 Commit type (optional)，后面是 feat、fix、chore、docs、style、refactor、perf、test、build。ci 没露出来。点 feat 后列表关掉，下拉框回到 Commit type (optional)。说明框写成 `feat: `，下面显示 6 chars。因为已有暂存文件，Commit 从浅色变成实心，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-type-feat/open.png` 和 `selected.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百六十九步 · 再选一个提交类型会换掉前缀

场景：Linux 上点 Changes，先点 Commit type 里的 feat，再打开列表点 chore。没有点 Commit、Amend、Generate、Stage All 或 Unstage All。

结果：点 feat 后说明框是 `feat: `，下面是 6 chars，下拉框回到 Commit type (optional)。再打开时列表仍是这一行打勾，后面是 feat、fix、chore、docs、style、refactor、perf、test、build，说明框还是 `feat: `。点 chore 后说明框变成 `chore: `，下面是 7 chars，没有写成 `chore: feat:`。下拉框又回到 Commit type (optional)。Commit 仍是实心，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-type-replace/feat.png`、`reopen.png` 和 `chore.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十步 · 换提交类型时留下正文

场景：Linux 上点 Changes，点 feat，把光标移到行尾，键入 keep，再打开列表点 chore。没有点 Commit，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：键入之后说明框是 `feat: keep`。列表再打开时这一行还在，第一行仍是 Commit type (optional)，后面是 feat、fix、chore、docs、style、refactor、perf、test、build。点 chore 后说明框变成 `chore: keep`，keep 还在，没有写成 `chore: feat: keep`。下拉框回到 Commit type (optional)。满 10 个字符后不再显示字数。Commit 仍是实心，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-type-body/body.png`、`reopen.png` 和 `replaced.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十一步 · 带作用域的前缀换类型时留下正文

场景：Linux 上点 Changes，在空的说明框里键入 `feat(ui): keep`，再打开列表点 chore。没有点 Commit，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：键入之后说明框是 `feat(ui): keep`。列表打开时这一行还在，第一行仍是 Commit type (optional)，后面是 feat、fix、chore、docs、style、refactor、perf、test、build。点 chore 后说明框变成 `chore: keep`。作用域 `(ui)` 被拿掉，keep 还在，没有写成 `chore: feat(ui): keep`。下拉框回到 Commit type (optional)。Commit 仍是实心，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-type-scope/typed.png`、`menu.png` 和 `replaced.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十二步 · 没闭合的作用域换类型时整段留下

场景：Linux 上点 Changes，在空的说明框里键入 `feat(api)`。括号没有闭合，也没有冒号。再打开列表点 chore。没有点 Commit，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：键入之后说明框是 `feat(api)`，下面是 9 chars。点 chore 后说明框变成 `chore: feat(api)`。原来的 `feat(api)` 整段留在冒号后面，没有被切成作用域。下拉框回到 Commit type (optional)。满 10 个字符后字数提示不再出现。Commit 仍是实心，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-type-open-scope/typed.png`、`menu.png` 和 `replaced.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十三步 · 只有空格时不能提交

场景：Linux 上点 Changes。说明框还是占位符 feat: your commit message here…。点进说明框，键入三个空格。没有点 Commit，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：占位符消失，下面显示 3 chars。已有暂存文件，但 Commit 仍是浅色 (138, 196, 247)，和键入之前同一个颜色，没有变成有正文时的实心 (4, 133, 248)。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-blank/before.png` 和 `spaces.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十四步 · 第一行超过 72 个字符时给出提示

场景：Linux 上点 Changes，在空的说明框里键入 73 个 a。没有换行。没有点 Commit，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：说明框里这一行在画面上折成两行。下面写着 `73 chars (first line > 72: 73)`。第一行计数仍是 73，没有被折行切成两行。已有暂存文件，Commit 变成实心 (4, 133, 247)，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-long-line/long.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十五步 · 换提交类型时留下后面的空行和正文

场景：Linux 上点 Changes，在空的说明框里键入 `feat: first`，按两次 Enter，再键入 `second`。打开 Commit type 列表，点 style。没有点 Commit，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：键入之后说明框是 `feat: first`，中间空一行，然后是 `second`。点 style 后第一行变成 `style: first`，空行和 `second` 还在，没有并成一行，也没有写成 `style: feat: first`。下拉框回到 Commit type (optional)。满 10 个字符，字数提示没有出现。Commit 仍是实心，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-type-lines/typed.png`、`menu.png` 和 `replaced.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十六步 · 中文说明换类型时整段留在前缀后面

场景：Linux 上点 Changes。说明框还是空的。把「更新说明」、一个空行和「正文」贴进去。下面是 8 chars。打开 Commit type 列表，点 chore。没有点 Commit，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：第一行变成 `chore: 更新说明`，空行和「正文」还在。开头的中文不是英文字母，没有被当成原来的类型前缀切掉，也没有写成 `chore: chore:`。下拉框回到 Commit type (optional)。加上前缀之后满 10 个字符，字数提示不再出现。Commit 变成实心，没有点它。Amend 和 Generate 仍是浅色。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-commit-type-zh/typed.png`、`menu.png` 和 `replaced.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十七步 · 给还没进 HEAD 的文件看 Blame

场景：Linux 上点 Changes，点已暂存的 `.gitmodules`。差异是单列，标题是 STAGED +3 -0，三行新增是 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src`。点标题上的 Blame。再点 Back to diff。没有点 Unstage、Stage All、Unstage All 或 Commit。

结果：Blame 没有列出行。红字是 `unknown error: git: the path '.gitmodules' does not exist in the given tree; class=Tree (14); code=NotFound (-3)`。标题仍是 `.gitmodules`，右边是 Back to diff。点回去之后，单列差异和原来的三行新增都回来了。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-blame/diff.png`、`blame.png` 和 `returned.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十八步 · 给未跟踪的空文件看 Blame

场景：Linux 上点 Changes，点未跟踪的 `.gitattributes`。这一行旁边出现 Stage。差异标题是 UNSTAGED +0 -0，没有新增行。点 Blame。再点 Back to diff。没有点 Stage，也没有点 Stage All。

结果：红字是 `unknown error: git: the path '.gitattributes' does not exist in the given tree; class=Tree (14); code=NotFound (-3)`。标题仍是 `.gitattributes`，右边是 Back to diff。点回去之后，空的 UNSTAGED +0 -0 差异回来了。文件仍是 0 字节。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-blame-untracked/diff.png`、`blame.png` 和 `returned.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百七十九步 · 给子模块链接看 Blame

场景：Linux 上点 Changes，点已暂存的 `vendor/replay`。差异是 STAGED +1 -0，新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`。点 Blame。再点 Back to diff。没有点 Unstage，也没有点 Unstage All。

结果：红字是 `unknown error: git: the path 'vendor' does not exist in the given tree; class=Tree (14); code=NotFound (-3)`。引号里是 `vendor`，不是 `vendor/replay`。标题仍是 `vendor/replay`，右边是 Back to diff。点回去之后，原来的 Subproject commit 那一行回来了。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-blame-gitlink/diff.png`、`blame.png` 和 `returned.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十步 · 换一个文件就退出 Blame

场景：Linux 上点 Changes，点已暂存的 `.gitmodules`，再点 Blame。红字是 `.gitmodules` 不在当前树上。没有点 Back to diff，改点未跟踪的 `.gitattributes`。没有点 Stage 或 Unstage。

结果：红字消失。差异标题换成 `.gitattributes`，是 UNSTAGED +0 -0，没有新增行，右边回到 Blame。未暂存这一行被标上，底色是 (223, 237, 248)。已暂存的 `.gitmodules` 仍是这个底色。两组各自保留标上的行，差异跟着刚点的文件。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-blame-switch/diff.png`、`blame.png` 和 `other.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十一步 · 按住 Ctrl 再点同一组的另一行

场景：Linux 上点 Changes，点已暂存的 `.gitmodules`。再按住 Ctrl 点已暂存的 `vendor/replay`。没有点 Unstage，也没有点 Unstage All。

结果：第一下只有 `.gitmodules` 是 (223, 237, 248)，`vendor/replay` 是白的 (248, 248, 248)，差异是 `.gitmodules` 的三行新增。按住 Ctrl 点下去之后，两行都是 (223, 237, 248)，从 y328 连到 y388。未跟踪的 `.gitattributes` 仍是白的。差异换成 `vendor/replay`，STAGED +1 -0，新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-ctrl-select/one.png` 和 `both.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十二步 · 再按住 Ctrl 点已标上的行会拿掉这一行

场景：Linux 上点 Changes。先点已暂存的 `.gitmodules`，再按住 Ctrl 点 `vendor/replay`，两行都标上。然后再按住 Ctrl 点 `.gitmodules`。没有点 Unstage，也没有点 Unstage All。

结果：第二次按住 Ctrl 之后，`.gitmodules` 的底色回到白的，`vendor/replay` 仍是 (223, 237, 248)，蓝色从 y357 到 y388。差异却回到刚点的 `.gitmodules`，STAGED +3 -0，三行新增还在。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-ctrl-toggle/both.png` 和 `toggled.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十三步 · 按住 Shift 按锚点把两行再标上

场景：Linux 上点 Changes。先点已暂存的 `.gitmodules`，按住 Ctrl 点 `vendor/replay`，再按住 Ctrl 点 `.gitmodules`。这时只有 `vendor/replay` 标着。再按住 Shift 点 `vendor/replay`。没有点 Unstage，也没有点 Unstage All。

结果：按住 Shift 之后，`.gitmodules` 和 `vendor/replay` 又都是 (223, 237, 248)，蓝色从 y325 到 y388。未跟踪的 `.gitattributes` 仍是白的。差异是 `vendor/replay`，STAGED +1 -0，新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-shift-select/before.png` 和 `range.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十四步 · 普通点击只留下这一行

场景：Linux 上点 Changes。两行已暂存文件都标上之后，普通点 `.gitmodules`。没有按 Ctrl，也没有按 Shift。没有点 Unstage，也没有点 Unstage All。

结果：只剩 `.gitmodules` 是 (223, 237, 248)，蓝色从 y325 到 y356。`vendor/replay` 回到白的。未跟踪的 `.gitattributes` 仍是白的。差异是 `.gitmodules`，STAGED +3 -0，三行新增是 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src`。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-plain-select/both.png` 和 `one.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十五步 · 空格拿掉当前行的标记

场景：Linux 上点 Changes，普通点已暂存的 `.gitmodules`，这一行标上。再按空格。没有点 Unstage，也没有点 Unstage All。

结果：空格之后，`.gitmodules` 的底色回到白的，列表里没有 (223, 237, 248)。`vendor/replay` 和未跟踪的 `.gitattributes` 也是白的。差异仍是 `.gitmodules`，STAGED +3 -0，三行新增是 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src`。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-space/marked.png` 和 `space.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十六步 · 向下键切到下一行已暂存文件

场景：Linux 上点 Changes，点已暂存的 `.gitmodules`。再按向下键。没有点 Unstage，也没有点 Unstage All。

结果：按键之前只有 `.gitmodules` 是 (223, 237, 248)，蓝色从 y325 到 y356。按向下键之后，标记移到 `vendor/replay`，蓝色从 y357 到 y388。`.gitmodules` 回到白的。差异换成 `vendor/replay`，STAGED +1 -0，新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-down/before.png` 和 `down.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十七步 · Ctrl+A 标上本组全部已暂存文件

场景：Linux 上点 Changes，点已暂存的 `.gitmodules`。再按 Ctrl+A。没有点 Unstage，也没有点 Unstage All。

结果：按键之前只有 `.gitmodules` 是 (223, 237, 248)，蓝色从 y325 到 y356。按 Ctrl+A 之后，`.gitmodules` 和 `vendor/replay` 都是这个底色，蓝色从 y325 到 y388。未跟踪的 `.gitattributes` 仍是白的。差异没有跟着换，仍是 `.gitmodules`，STAGED +3 -0，三行新增是 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src`。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-ctrl-a/before.png` 和 `all.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十八步 · Shift+F10 打开未跟踪文件的菜单

场景：Linux 上点 Changes，点未跟踪的 `.gitattributes`。再按 Shift+F10。没有点 Discard changes…，也没有点 Add to .gitignore…。

结果：按键之前没有菜单。差异是 `.gitattributes`，UNSTAGED +0 -0。按 Shift+F10 之后，菜单标题是 `.gitattributes`，下面是红色的 Discard changes… 和 Add to .gitignore…。红色文字在 y227 到 y238。文件仍是 0 字节。已暂存的 `.gitmodules` 和 `vendor/replay` 还在。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-shift-f10/before.png` 和 `menu.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百八十九步 · Escape 关掉未跟踪文件的菜单

场景：Linux 上点 Changes，点未跟踪的 `.gitattributes`，按 Shift+F10 打开菜单。再按 Escape。没有点 Discard changes…，也没有点 Add to .gitignore…。

结果：菜单开着时，红色的 Discard changes… 在 y227 到 y239，下面还有 Add to .gitignore…。按 Escape 之后，这块红色文字消失，没有弹出删除确认。差异仍是 `.gitattributes`，UNSTAGED +0 -0。文件仍是 0 字节。已暂存的 `.gitmodules` 和 `vendor/replay` 还在。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-menu-escape/menu.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十步 · 键盘把未跟踪文件菜单移到加入忽略

场景：Linux 上点 Changes，点未跟踪的 `.gitattributes`，按 Shift+F10 打开菜单。再按 Tab，按向下键，按 Enter。对话框出来后按 Escape。没有点 Add。

结果：打开的是 Add to .gitignore。说明是把所选模式追加到仓库根的 .gitignore。范围是 File path `.gitattributes`。蓝色按钮在 y384 到 y487。没有出现红色的删除确认。Escape 之后对话框消失，`.gitattributes` 仍在未暂存，差异仍是 UNSTAGED +0 -0。文件仍是 0 字节。没有 `.gitignore`。已暂存的 `.gitmodules` 和 `vendor/replay` 还在。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。截图在 `linux-changes-menu-keyboard/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十一步 · 键盘打开丢弃未跟踪文件的确认后取消

场景：Linux 上点 Changes，点未跟踪的 `.gitattributes`，按 Shift+F10 打开菜单。再按 Tab，按 Enter。没有按向下键。确认框出来后按 Escape。没有点 Delete file。

结果：标题是 Discard changes in ".gitattributes"?。说明写着这个文件没有被跟踪，丢弃会从磁盘永久删除。红色按钮是 Delete file，大约在 y419 到 y446。Escape 之后确认框消失。`.gitattributes` 仍在未暂存，差异仍是 UNSTAGED +0 -0。文件仍是 0 字节。没有 `.gitignore`。已暂存的 `.gitmodules` 和 `vendor/replay` 还在。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。截图在 `linux-changes-menu-discard/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十二步 · 按住 Ctrl 的向下键不改标记

场景：Linux 上点 Changes，点已暂存的 `.gitmodules`。按住 Ctrl 再按向下键，再按空格。没有点 Unstage，也没有点 Unstage All。

结果：按住 Ctrl 按向下键之后，画面和按键之前相同。只有 `.gitmodules` 是 (223, 237, 248)，蓝色从 y325 到 y356。再按空格，`vendor/replay` 也标上，蓝色从 y325 连到 y388。未跟踪的 `.gitattributes` 仍是白的。差异换成 `vendor/replay`，STAGED +1 -0，新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`。`.gitmodules` 仍标着。两行旁边仍是 A，还在暂存区。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-changes-ctrl-down/before.png`、`ctrl.png` 和 `space.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十三步 · Shift+F10 打开历史行菜单

场景：Linux 上点 History，点 `fetch-replay`。这一行被选中，蓝色从 y91 到 y118。再按 Shift+F10。然后按 Escape。没有点菜单里的任何一项。

结果：菜单列出 New Branch…、New Tag…、Checkout Commit、Reset 'main' to Here…、Cherry-pick Commit…、Revert Commit…、Copy Commit SHA 和 Copy Commit Info。Escape 之后菜单消失，画面回到按键之前。详情仍是 No file changes in this commit。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。`1f49f4e` 本身没有文件差异。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-shift-f10/before.png`、`menu.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十四步 · 键盘复制历史行的完整提交号

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按六次向下键，按 Enter。没有点 Checkout、Reset、Cherry-pick 或 Revert。

结果：剪贴板是 `1f49f4e7fa2fa6b51d136da1f5c33b8a3f2f80eb`，和 `git rev-parse 1f49f4e` 相同。菜单关掉，没有弹出确认框。详情仍是 fetch-replay，变更文件是 0。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-copy-sha/menu.png` 和 `copied.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十五步 · 键盘复制历史行的提交说明

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按七次向下键，按 Enter。没有点 Checkout、Reset、Cherry-pick 或 Revert。

结果：剪贴板是四行：完整提交号 `1f49f4e7fa2fa6b51d136da1f5c33b8a3f2f80eb`、`Author: Replay`、`Date: 11/30/2026, 7:36:26 PM`、空行后的 `fetch-replay`。作者和标题与 `git log` 一致。菜单关掉，没有弹出确认框。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-copy-info/menu.png` 和 `copied.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十六步 · 键盘打开从历史行新建分支后取消

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按 Enter。没有输入分支名，没有点 Create。按 Escape。

结果：对话框标题是 New branch from "1f49f4e"。说明是在这个提交上建本地分支，当前分支保持检出。输入框占位符是 feature/my-branch。Create 按钮在 y447 到 y474。Escape 之后对话框消失。本地分支仍是 main、recovery-eaeb70e、replay-wt。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-new-branch/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十七步 · 键盘检出另一条提交时先停在确认框

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按两次向下键，按 Enter。确认框出来后按 Escape。没有点 Discard，也没有点 Stash & switch。

结果：对话框标题是 Switch to 1f49f4e?。说明写着工作副本有 3 个未提交文件，可以丢弃，或者贮藏后再切过去。按钮是 Cancel、红色的 Discard、蓝色的 Stash & switch。Escape 之后对话框消失。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-checkout-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十八步 · 键盘打开历史行的标签框后关掉

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按一次向下键，按 Enter。没有输入标签名，没有点 Create tag。按 Escape。

结果：对话框标题是 Tags on 1f49f4e。上面写着 No tags on this commit。名字框的占位符是 tag name (e.g. v1.2.0)，说明框写着注释可留空。Escape 之后对话框消失。`git tag` 仍是空的。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-new-tag/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第五百九十九步 · 键盘打开重置确认后取消

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按三次向下键，按 Enter。确认框出来后按 Escape。没有点红色的 Reset — discard changes。

结果：对话框标题是 Reset "main" to 1f49f4e?。说明写着这是硬重置，分支会移动，未提交的改动会被丢掉，不能自动撤销，reflog 留着记录。红色按钮是 Reset — discard changes。Escape 之后对话框消失，红色按钮也不见了。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-history-reset-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百步 · 键盘打开拣选确认后取消

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按四次向下键，按 Enter。确认框出来后按 Escape。没有点 Cherry-pick。

结果：对话框标题是 Cherry-pick 1f49f4e?。说明写着会把 fetch-replay 应用到当前分支，保留原作者，工作副本必须干净。蓝色按钮是 Cherry-pick。Escape 之后对话框消失。没有 CHERRY_PICK_HEAD，也没有 REVERT_HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-cherry-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零一步 · 键盘打开还原确认后取消

场景：Linux 上点 History，点 `fetch-replay`，按 Shift+F10 打开菜单。再按 Tab，按五次向下键，按 Enter。确认框出来后按 Escape。没有点红色的 Revert。

结果：对话框标题是 Revert 1f49f4e?。说明写着会在当前分支生成一条撤销 fetch-replay 的提交，工作副本必须干净。红色按钮是 Revert，大约在 y419 到 y446。Escape 之后对话框消失，红色按钮也不见了。没有 REVERT_HEAD，也没有 CHERRY_PICK_HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-revert-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零二步 · 当前提交的历史菜单里检出是淡的

场景：Linux 上点 History，点 `seed`。这一行被选中，蓝色从 y119 到 y146。再按 Shift+F10。没有点菜单里的任何一项。按 Escape。

结果：详情是 README.md，+1 -0，新增行是 seed。菜单里 Checkout Commit 在 y264 到 y273，字的最深约 135。旁边的 New Branch、New Tag、Reset 最深是 27。Escape 之后菜单消失。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-head-menu/before.png`、`menu.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零三步 · 从更多操作用键盘打开标签框后关掉

场景：Linux 上点 History，点 `seed`。再点详情里的 More actions，请求点 (1124, 428)。菜单打开后按 Tab，再按 Enter。没有输入标签名，没有点 Create tag。按 Escape。

结果：菜单列出 Tag、Cherry-pick、Revert。对话框标题是 Tags on eaeb70e。上面写着 No tags on this commit。名字框的占位符是 tag name (e.g. v1.2.0)。蓝色 Create tag 在 y350 到 y385。Escape 之后对话框消失，More actions 留下一圈蓝边，大约在 x1080 到 x1179、y404 到 y431。详情仍是 README.md，新增行是 seed。`git tag` 仍是空的。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。截图在 `linux-history-more-tag/before.png`、`menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零四步 · 从更多操作用键盘打开拣选确认后取消

场景：Linux 上点 History，点 `seed`。再点详情里的 More actions，请求点 (1124, 428)。菜单打开后按 Tab，再按一次向下键，再按 Enter。没有点蓝色的 Cherry-pick。按 Escape。

结果：对话框标题是 Cherry-pick eaeb70e?。说明写着会把 seed 应用到当前分支，保留原作者，工作副本必须干净。蓝色按钮是 Cherry-pick，大约在 y419 到 y446。Escape 之后对话框消失，More actions 留下一圈蓝边，大约在 x1080 到 x1179、y404 到 y431。没有 CHERRY_PICK_HEAD，也没有 REVERT_HEAD。详情仍是 README.md，新增行是 seed。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-history-more-cherry/before.png`、`menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零五步 · 从更多操作用键盘打开还原确认后取消

场景：Linux 上点 History，点 `seed`。再点详情里的 More actions，请求点 (1124, 428)。菜单打开后按 Tab，再按两次向下键，再按 Enter。没有点红色的 Revert。按 Escape。

结果：对话框标题是 Revert eaeb70e?。说明写着会在当前分支生成一条撤销 seed 的提交，工作副本必须干净。红色按钮是 Revert，大约在 y419 到 y446。Escape 之后对话框消失，红色按钮也不见了，More actions 留下一圈蓝边，大约在 x1080 到 x1179、y404 到 y431。没有 REVERT_HEAD，也没有 CHERRY_PICK_HEAD。详情仍是 README.md，新增行是 seed。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-history-more-revert/before.png`、`menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零六步 · 用键盘从搜索定位到 seed

场景：Linux 上点 History，先点 `fetch-replay`，请求点 (290, 121)。再点 Search commits，请求点 (1051, 95)。键入 seed。结果出来后按 Tab，再按 Enter。没有点结果行。

结果：搜索框里是 seed。结果行是 eaeb70e seed。下面写着 Searched 2 of 2 commits。按键之前历史选中的是 fetch-replay，详情是 No file changes in this commit。Enter 之后对话框关掉，选中改到 seed，蓝色从 y119 到 y146。详情是 README.md，+1 -0，新增行是 seed。Search commits 留下一圈蓝边。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-history-search-key/before.png`、`open.png`、`typed.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零七步 · 用短提交号从搜索定位到另一条提交

场景：Linux 上点 History，先点 `seed`，请求点 (280, 149)。再点 Search commits，请求点 (1051, 95)。键入 `1f49f4e`。结果出来后按 Tab，再按 Enter。没有点结果行。

结果：搜索框里是 1f49f4e。结果行是 1f49f4e fetch-replay。下面写着 Searched 2 of 2 commits。按键之前历史选中的是 seed，蓝色从 y119 到 y146，详情是 README.md。Enter 之后对话框关掉，选中改到 fetch-replay，蓝色从 y91 到 y118。详情标题是 fetch-replay，变更文件是 0，差异写着 No file changes in this commit。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-history-search-sha/before.png`、`open.png`、`typed.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零八步 · 用键盘从路径历史定位回 seed

场景：Linux 上点 History，点 `seed`，请求点 (280, 149)。再点 Path history，请求点 (600, 392)。列表出来后按 Tab，再按 Enter。没有点那一行，也没有按 Escape。

结果：对话框标题是 Path history。说明是 Exact path along first parents from this commit. Earlier names are separate. README.md。下面一行是 eaeb70e seed。Enter 之后对话框消失。历史仍选中 seed，蓝色从 y119 到 y146。详情仍是 README.md，新增行是 seed。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-path-history-key/before.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百零九步 · 用键盘打开切分支确认后取消

场景：Linux 上点侧栏 `recovery-eaeb70e`，请求点 (80, 320)。再按 Shift+F10。按 Tab，再按 Enter。没有点红色 Discard，也没有点蓝色 Stash & switch。按 Escape。

结果：菜单标题是 recovery-eaeb70e。第一项是 Checkout，后面还有 Push、New Branch、New Tag、Tracking、Rename、红色 Delete、Copy Branch Name、Merge into current、Rebase current onto this 和 Interactive rebase。对话框标题是 Switch to recovery-eaeb70e?。说明写着工作副本有 3 个未提交文件。红色 Discard 和蓝色 Stash & switch 都在 y419 到 y446。Escape 之后这两个按钮消失。侧栏 main 仍标着 HEAD。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-branch-checkout-key/before.png`、`menu.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百一十步 · 用键盘复制侧栏分支名

场景：Linux 上点侧栏 `recovery-eaeb70e`，请求点 (80, 320)。再按 Shift+F10。按 Tab，再按七次向下键，再按 Enter。没有点 Checkout、Delete、Merge 或 Rebase。

结果：菜单关掉。状态栏写着 Copied to clipboard。X11 剪贴板是 `recovery-eaeb70e`。侧栏这一行还在，main 仍标着 HEAD。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-branch-copy-key/before.png`、`menu.png` 和 `copied.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百一十一步 · 取消停用子模块

场景：Linux 上点侧栏 `vendor/replay` 的 Deinit，请求点 (194, 568)。没有点红色的 Deinit。按 Escape。

结果：对话框标题是 Deinit submodule vendor/replay?。说明写着会从 `.git/config` 去掉登记，检出不动，`.gitmodules` 里的条目还在，要再 Init 才恢复。红色 Deinit 在 y423 到 y450。Escape 之后红色按钮消失。`git config --get submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。关掉之后历史详情写成 No commit selected，x320 上没有选中行的蓝色。侧栏 main 仍标着 HEAD。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-submodule-deinit-cancel/dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百一十二步 · 用键盘收起添加子模块的表单

场景：Linux 上点侧栏 Add submodule，请求点 (110, 600)。表单出来后点进路径框，请求点 (140, 645)。按 Tab，再按 Space。没有在两个框里输入，没有点 Add。

结果：表单里两个占位符是 Submodule URL 和 Path, e.g. libs/util。Tab 再 Space 之后这两个框消失，侧栏回到 Add submodule。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。`submodule.vendor/replay.url` 仍是 `file:///tmp/gw-sub-src`。侧栏 main 仍标着 HEAD。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-submodule-add-cancel/form.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百一十三步 · 搜索没有匹配的提交

场景：Linux 上点 History，点 `seed`，请求点 (280, 149)。再点 Search commits，请求点 (1051, 95)。键入 zzzz。没有点结果，也没有按 Enter。按 Escape。

结果：搜索框里是 zzzz。下面写着 No matches in the commits searched.，再下面是 Searched 2 of 2 commits。没有结果行。Escape 之后对话框消失。历史仍选中 seed，蓝色从 y119 到 y146。详情仍是 README.md，新增行是 seed。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-history-search-empty/before.png`、`typed.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。


## 第六百一十四步 · 缺失的上次仓库不挡住启动

场景：Linux 上工作区里 seed 是可用检出，后面还有缺失的 linked，路径 `/tmp/gw-wt-out/linked` 不存在。把工作区上次打开的仓库和布局里记住的仓库都改成这条缺失记录，再启动。没有点 linked。退出后把记住的仓库改回 `repo-replay`。

结果：启动后选中的页签是 seed，蓝色下划线在 y48，从 x0 到 x56。旁边的 linked 带着橙色缺失点，大约 x113 到 x118、y31 到 y34。历史列出 fetch-replay 和 seed。侧栏 main 标着 HEAD。没有选中提交。退出后上次打开的仓库是 `repo-replay`，缺失行仍是 missing，位置仍是 1。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-missing-saved-repo/opened.png` 和 `history.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。


## 第六百一十五步 · 点缺失页签不会切走检出

场景：Linux 上页签 seed 是可用检出，旁边的 linked 路径 `/tmp/gw-wt-out/linked` 不存在。左键点 linked，请求点 (100, 40)。再在同一点右键。没有点 Move Left、Move Right、Relink... 或 Remove。按 Escape。

结果：左键之后选中的页签仍是 seed，蓝色下划线仍在 y48，从 x0 到 x56。这一帧和点之前的像素一致。历史仍是 fetch-replay 和 seed。侧栏 main 仍标着 HEAD。右键菜单标题是 linked，下面是 Move Left、Move Right、Relink... 和红色的 Remove。Escape 之后菜单消失，画面回到点之前。缺失行仍是 missing，位置仍是 1，上次打开的仓库仍是 `repo-replay`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-missing-tab-click/before.png`、`clicked.png`、`menu.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。


## 第六百一十六步 · 取消修订最近一次提交

场景：Linux 上点 Changes，请求点 (70, 145)。再点下面的 Amend，请求点 (470, 750)。没有点对话框里的蓝色 Amend，也没有点 Commit。按 Escape。

结果：对话框标题是 Amend the most recent commit?。说明是 This rewrites history: staged changes and the edited message will replace your last commit. The previous commit stays recoverable from the Reflog.。没有上游警告。蓝色 Amend 在 y429 到 y456、x523 到 x821。Escape 之后对话框消失。说明框仍是占位符 feat: your commit message here…，下面的按钮仍是 Amend 和 Commit。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-amend-cancel/changes.png`、`amend.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。


## 第六百一十七步 · 子模块链接的差异可以并排再收回

场景：Linux 上点 Changes，请求点 (70, 145)。再点已暂存的 `vendor/replay`，请求点 (320, 384)。点差异右上角的分栏图标，请求点 (1176, 124)，再点同一个图标。没有点 Unstage，也没有点 Unstage All 或 Blame。

结果：单列时标题是 vendor/replay，STAGED +1 -0，新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`，绿字大约从 x801 起。并排后左边空着，行号和这一行挪到右边，大约从 x993 起。再点一次，绿字回到 x801。这一行仍标着 A，还在暂存区。侧栏 main 仍标着 HEAD。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是三条。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-gitlink-split/unified.png`、`split.png` 和 `back.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百一十八步 · 取消重命名当前工作区

场景：Linux 上点 Workspace，请求点 (105, 27)。点 Rename，请求点 (80, 88)。没有改名称框里的字，没有点 Save，按 Escape。

结果：菜单五项是 New、Rename、Export、Import、Delete。对话框标题是 Rename "Replay"，名称框里是 Replay，按钮是 Cancel 和蓝色 Save。Escape 后对话框消失，历史仍停在未选中提交。档案里 `ws-replay` 的名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-workspace-rename-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点 New、Export、Import、Delete 或 Save。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百一十九步 · 取消删除当前工作区

场景：Linux 上点 Workspace，请求点 (105, 27)。点 Delete，请求点 (75, 162)。没有点红色 Delete，按 Escape。

结果：对话框标题是 Delete "Replay"?。说明是 This removes the workspace and its repo references from GitWave. It does not delete the local repositories themselves.。按钮是 Cancel 和红色 Delete，红色在 y412 到 y439、x494 到 x821。Escape 后对话框消失，历史仍停在未选中提交，侧栏 main 仍标着 HEAD。档案里 `ws-replay` 的名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。两条仓库还在：`repo-replay` 是 active，`r-18ece9fe86ad1ad7` 仍是 missing。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-workspace-delete-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点红色 Delete。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十步 · 取消导出当前工作区

场景：Linux 上点 Workspace，请求点 (105, 27)。点 Export，请求点 (80, 116)。没有改路径，没有点蓝色 Export，按 Escape。

结果：对话框标题是 Export workspace。说明是 Writes a .gitwave-workspace.json with the workspace name and repo paths. API keys are never included.。路径框预填 `Replay.gitwave-workspace.json`。按钮是 Cancel 和蓝色 Export，蓝色在 y434 到 y461、x494 到 x821。Escape 后对话框消失。磁盘上没有 `Replay.gitwave-workspace.json`。档案里 `ws-replay` 的名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。两条仓库还在。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-workspace-export-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点蓝色 Export。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十一步 · 取消导入工作区

场景：Linux 上点 Workspace，请求点 (105, 27)。点 Import，请求点 (78, 144)。路径框留空，没有点 Import，按 Escape。

结果：对话框标题是 Import workspace。说明是 Reads a .gitwave-workspace.json, creates a new workspace and re-adds repos that exist on disk.。路径框是空的，占位符是 source .gitwave-workspace.json path。Import 是浅色 (136, 194, 246)，在 y434 到 y461、x494 到 x821，不是实心 (4, 133, 247)。Escape 后对话框消失。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。两条仓库还在。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-workspace-import-cancel/menu.png`、`dialog.png` 和 `after.png`。没有输入路径，也没有点 Import。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十二步 · 取消从页签移除当前仓库

场景：Linux 上右键 seed 页签，请求点 (20, 40)。点 Remove，请求点 (82, 194)。没有点红色 Remove，也没有点 Move Right，按 Escape。

结果：菜单标题是 seed。Move Left 最深是 (136, 136, 137)，Move Right 最深是 (27, 27, 29)，Remove 是红色 (255, 55, 55)。对话框标题是 Remove "gw-wt-repo"?。路径是 `/tmp/gw-wt-repo`。说明是 Removes the workspace reference.，以及 The local directory and its .git/ folder are not touched.。按钮是 Cancel 和红色 Remove，红色 (255, 56, 60) 在 y437 到 y464、x494 到 x821。Escape 后对话框消失，页签仍是 seed 和 linked。档案里 `repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`last_active_repo_id` 仍是 `repo-replay`，`updated_at` 仍是 1796119496。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-repo-remove-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点红色 Remove，也没有点 Move Right。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十三步 · 取消从页签移除缺失仓库

场景：Linux 上右键 linked 页签，请求点 (100, 40)。点 Remove，请求点 (150, 234)。没有点红色 Remove，也没有点 Move Left，按 Escape。

结果：菜单标题是 linked。Move Left 最深是 (27, 27, 29)，Move Right 最深是 (136, 136, 137)，Relink... 是深色，Remove 是红色 (255, 55, 55)。对话框标题是 Remove "linked"?。路径是 `/tmp/gw-wt-out/linked`。说明是 Removes the workspace reference.，以及 The local directory and its .git/ folder are not touched.。按钮是 Cancel 和红色 Remove，红色 (255, 56, 60) 在 y437 到 y464、x494 到 x821。Escape 后对话框消失，页签仍是 seed 和 linked。档案里 `r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`repo-replay` 仍是 active、位置 0。`last_active_repo_id` 仍是 `repo-replay`，`updated_at` 仍是 1796119496。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-missing-remove-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点红色 Remove，也没有点 Move Left。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十四步 · 取消添加远端

场景：Linux 上右键收起的 Remotes，请求点 (40, 632)。菜单出来后按 Tab，再按 Enter。没有输入名称或地址，没有点 Add，按 Escape。

结果：菜单只有 Add remote。对话框标题是 Add remote。名称框占位符是 name (e.g. origin)，地址框占位符是 URL (https:// or git@…)。两个框都是空的。Add 是浅色 (136, 194, 246)，在 y424 到 y451、x523 到 x821，不是实心蓝。Escape 后对话框消失，Remotes 仍收着。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-add-remote-cancel/menu.png`、`dialog.png` 和 `after.png`。没有点 Add，也没有获取。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十五步 · 取消空的克隆表单

场景：Linux 上点 Repository，请求点 (180, 27)。点 Clone，请求点 (160, 88)。两个框都留空，没有点 Clone，也没有点 Fetch，按 Escape。

结果：对话框标题是 Clone remote repo。说明是 Copy a remote repository into a local folder.。URL 框是空的，占位符是 https://github.com/user/repo.git or git@github.com:user/repo.git。检测到的协议是 —。目标路径框是空的，占位符是 ./repo。Clone 是浅色 (136, 194, 246)，在 y485 到 y512、x494 到 x821，不是实心 (4, 133, 247)。Escape 后对话框消失，历史仍停在未选中提交。没有出现名为 repo 的目录。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-clone-empty-cancel/menu.png`、`dialog.png` 和 `after.png`。没有输入，也没有点 Clone。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。


## 第六百二十六步 · 取消空的初始化表单

场景：Linux 上点 Repository，请求点 (180, 27)。点 Init，请求点 (160, 60)。路径框留空，没有点浏览，也没有点 Create，按 Escape。

结果：对话框标题是 Initialize new repo。说明是 Create a fresh Git repository in an empty folder.。路径框是空的，占位符是 /Users/me/projects/new。Create 是浅色 (136, 194, 246)，在 y438 到 y465、x494 到 x821，不是实心 (4, 133, 247)。Escape 后对话框消失，历史仍停在未选中提交。`/Users/me/projects/new` 不存在。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-init-empty-cancel/menu.png`、`dialog.png` 和 `after.png`。没有输入，也没有点 Create。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十七步 · 取消空的添加本地仓库表单

场景：Linux 上点 Repository，请求点 (180, 27)。点 Add，请求点 (160, 116)。路径框留空，没有点浏览，没有按 Enter，也没有点 Add，按 Escape。

结果：对话框标题是 Add existing local repos。说明是 Register one or more existing Git working trees with this workspace.。路径框是空的，占位符是 /Users/me/projects/existing。提示是 Pick one or more folders, or type a path and press Enter.。按钮是 Add 0 repositories，浅色 (136, 194, 246)，在 y468 到 y495、x494 到 x821，不是实心 (4, 133, 247)。Escape 后对话框消失，历史仍停在未选中提交。`/Users/me/projects/existing` 不存在。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。本地分支仍是 main、recovery-eaeb70e、replay-wt。HEAD 的 reflog 第一条仍是 `eaeb70e`。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-add-empty-cancel/menu.png`、`dialog.png` 和 `after.png`。没有输入，也没有点 Add，也没有点 Fetch。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十八步 · 取消从第二条恢复记录建分支

场景：Linux 上点侧栏 Recovery，请求点 (36, 694)。侧栏往下滚，直到第二条 Operation 露出来。点 12/1/2026, 1:56:53 AM 这一条，请求点 (40, 724)。点 Recovery branch，请求点 (80, 732)。没有点 Create branch，也没有点 Reset branch here，按 Escape。

结果：范围里 HEAD 是选中的。第二条记录的时间是 12/1/2026, 1:56:53 AM。对话框标题是 Create recovery branch。说明是 Branch the current state at bc652f7 so the commits stay reachable.。名称框预填 recovery-bc652f7。Create branch 是实心 (4, 133, 247)，在 y432 到 y459、x702 到 x784。Escape 后对话框消失，这一条仍选中。没有出现分支 recovery-bc652f7。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-recovery-branch-cancel/open.png`、`row.png`、`dialog.png` 和 `after.png`。没有点 Create branch。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百二十九步 · 第二条恢复记录没有服务商可解释

场景：Linux 上点侧栏 Recovery，请求点 (36, 694)。侧栏往下滚，点 12/1/2026, 1:56:53 AM 这一条，请求点 (40, 724)。点 AI explain，请求点 (145, 764)。没有点 Recovery branch，也没有点 Reset branch here。

结果：没有对话框。状态栏红字是 No AI provider is configured for this workspace。文字采样 (204, 64, 103)，下划线 (197, 62, 81) 在 y774 到 y775。这一条仍选中。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。没有出现分支 recovery-bc652f7。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-recovery-explain/open.png`、`row.png` 和 `explain.png`。没有点 Create branch，也没有点 Reset。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十步 · 取消从初始提交再建恢复分支

场景：Linux 上点侧栏 Recovery，请求点 (36, 694)。侧栏往下滚，点 Initial commit，请求点 (40, 752)。点 Recovery branch，请求点 (70, 716)。没有点 Create branch，也没有点 Reset branch here，按 Escape。

结果：详情是 Initial commit · commit (initial): seed。对话框标题是 Create recovery branch。说明是 Branch the current state at eaeb70e so the commits stay reachable.。名称框预填 recovery-eaeb70e，这个分支已经存在。Create branch 是实心 (4, 133, 247)，在 y432 到 y459、x702 到 x784。Escape 后对话框消失，这一条仍选中。recovery-eaeb70e 仍指向 `eaeb70e`。本地分支仍是 main、recovery-eaeb70e、replay-wt，没有第二条同名分支。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-recovery-initial-cancel/row.png`、`dialog.png` 和 `after.png`。没有点 Create branch。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十一步 · 空的恢复分支名不能创建

场景：Linux 上点侧栏 Recovery，请求点 (36, 694)。侧栏往下滚，点 Initial commit，请求点 (40, 752)。点 Recovery branch，请求点 (70, 716)。名称框先是 recovery-eaeb70e。点名称框，请求点 (598, 403)，全选后删掉。没有点 Create branch，也没有按 Enter，按 Escape。

结果：删掉之后名称框是空的。Create branch 从实心 (4, 133, 247) 变成浅色 (136, 194, 246)，位置仍是 y432 到 y459、x702 到 x784。说明仍是 Branch the current state at eaeb70e so the commits stay reachable.。Escape 后对话框消失。recovery-eaeb70e 仍指向 `eaeb70e`。本地分支仍是 main、recovery-eaeb70e、replay-wt，没有新分支。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-recovery-empty-name/row.png`、`filled.png`、`dialog.png` 和 `after.png`。没有点 Create branch。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十二步 · 取消把分支重置到另一条恢复记录

场景：Linux 上点侧栏 Recovery，请求点 (36, 694)。侧栏往下滚，点 12/1/2026, 1:56:53 AM 这一条，请求点 (40, 724)。点 Reset branch here，请求点 (55, 764)。没有点红色 Reset — discard changes，按 Escape。

结果：对话框标题是 Reset "main" to bc652f7?。说明是 Hard reset: the branch moves and uncommitted changes are discarded. This cannot be undone automatically — the reflog keeps a record.。红色按钮是 Reset — discard changes，颜色 (255, 56, 60)，在 y423 到 y450、x644 到 x784。Escape 后对话框消失，这一条仍选中。HEAD 仍是 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-recovery-reset-other/row.png`、`dialog.png` 和 `after.png`。没有点红色按钮。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十三步 · 取消把当前分支交互式变基到 replay-wt

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按十次向下键，再按 Enter。没有点 Start rebase，按 Escape。

结果：菜单标题是 replay-wt。最后一项 Interactive rebase 被标上。对话框标题是 Interactive rebase onto replay-wt。说明是 Drag to reorder. Actions: pick / reword / edit / squash / fixup / drop. Does not auto-push.。红字是 Working copy has 3 uncommitted files — commit or stash before rebasing。下面写着 Already up to date with replay-wt.。待重放的提交是空的。Start rebase 是浅色 (136, 194, 246)，在 y430 到 y457、x840 到 x912。Escape 后对话框消失。没有 .git/rebase-merge，也没有 .git/rebase-apply。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-irebase-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Start rebase。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十四步 · 脏工作区不能把当前分支变基到 replay-wt

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按九次向下键，再按 Enter。没有点 Interactive rebase，也没有点 Merge into current。

结果：菜单标题是 replay-wt。Rebase current onto this 被标上。按 Enter 后菜单关掉，没有对话框。状态栏红字是 Working copy has 3 uncommitted files. Discard them, or stash, switch, and re-apply the stash on the new branch.。文字采样 (204, 65, 104)，下划线 (197, 62, 81) 在 y774 到 y775。没有 .git/rebase-merge，也没有 .git/rebase-apply。侧栏 replay-wt 仍被选中，main 仍标着 HEAD。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-rebase-replay-wt/row.png`、`focus.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十五步 · 取消把 replay-wt 合并进当前分支

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按八次向下键，再按 Enter。没有点 Merge，按 Escape。

结果：菜单标题是 replay-wt。Merge into current 被标上。对话框标题是 Merge branch。说明是 Merge replay-wt into main.。来源是 replay-wt，目标是 main，选项是 Auto — fast-forward when possible。下面写着 Already up to date。Merge 是浅色 (136, 194, 246)，在 y483 到 y510、x527 到 x816。Escape 后对话框消失。没有 .git/MERGE_HEAD。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-merge-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Merge。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十六步 · 取消切换到 replay-wt

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按 Enter。没有点红色 Discard，也没有点蓝色 Stash & switch，按 Escape。

结果：菜单标题是 replay-wt。第一项 Checkout 被标上。对话框标题是 Switch to replay-wt?。说明是 Working copy has 3 uncommitted files. Discard them, or stash, switch, and re-apply the stash on the new branch.。红色 Discard 是 (255, 56, 60)，在 y419 到 y446、x520 到 x640。蓝色 Stash & switch 是 (4, 133, 247)，在 y419 到 y446、x659 到 x816。Escape 后这两个按钮消失。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。stash 仍是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-switch-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Discard，也没有点 Stash & switch。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十七步 · 取消删除 replay-wt

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按六次向下键，再按 Enter。没有勾选 Also delete corresponding remote branch，没有点红色 Delete，按 Escape。

结果：菜单标题是 replay-wt。红色 Delete 被标上。对话框标题是 Delete Branch。说明是 Delete local branch from your repository。分支名是 replay-wt。Also delete corresponding remote branch 没有勾上。这项的文字是深色 (57, 55, 58)，不是淡字，所以可以勾。红色 Delete 是 (255, 56, 60)，在 y459 到 y486、x528 到 x816。Escape 后对话框消失。本地分支仍是 main、recovery-eaeb70e、replay-wt。`origin/replay-wt` 仍是 `eaeb70e`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。三条本地分支都指向 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-delete-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点红色 Delete。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十八步 · 取消把 replay-wt 推到 origin

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按一次向下键，再按 Enter。没有点蓝色 Push，按 Escape。

结果：菜单标题是 replay-wt。Push to 'origin'… 被标上。对话框标题是 Push。说明是 Push local branch "replay-wt" to "origin"?。Push 是实心 (4, 133, 247)，在 y398 到 y425、x528 到 x816。Escape 后对话框消失。`origin/replay-wt` 仍是 `eaeb70e`。`origin/main` 仍是 `1f49f4e`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-push-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Push。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百三十九步 · 取消给 replay-wt 设置跟踪

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按四次向下键，再按 Enter。没有改下拉框，没有点 Set tracking，按 Escape。

结果：菜单标题是 replay-wt。Tracking… 被标上。对话框标题是 Tracking — replay-wt。说明是 Current upstream: No upstream. Pick the remote branch this branch should track.。下拉框停在 No upstream。Set tracking 是实心 (4, 133, 247)，在 y449 到 y476、x527 到 x816。Escape 后对话框消失。`git branch -vv` 里 main、recovery-eaeb70e、replay-wt 都没有上游，三条都指向 `eaeb70e`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-tracking-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Set tracking。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十步 · 名称不变时不能重命名 replay-wt

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按五次向下键，再按 Enter。没有改名称框里的字，没有点 Rename，按 Escape。

结果：菜单标题是 replay-wt。Rename… 被标上。对话框标题是 Rename Branch。名称框仍是 replay-wt。Rename 是浅色 (120, 185, 238)，在 y421 到 y448、x526 到 x817。Escape 后对话框消失。本地分支仍是 main、recovery-eaeb70e、replay-wt。`replay-wt` 仍指向 `eaeb70e`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。三条都没有上游。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-rename-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Rename。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十一步 · 空名字不能从 replay-wt 新建分支

场景：Linux 上点侧栏 replay-wt，请求点 (80, 360)。按 Shift+F10，再按 Tab，再按两次向下键，再按 Enter。没有在名称框里输入，没有点 Create，按 Escape。

结果：菜单标题是 replay-wt。New Branch… 被标上。对话框标题是 New branch from "replay-wt"。说明是 Creates a local branch at this tip; the current branch stays checked out.。名称框是空的，占位符是 feature/my-branch。Create 是浅色 (120, 185, 238)，在 y447 到 y474、x525 到 x818。Escape 后对话框消失。没有出现分支 feature/my-branch。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-newbranch-replay-wt/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Create。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十二步 · 当前分支的检出和删除都被跳过

场景：Linux 上点侧栏 main，请求点 (80, 270)。按 Shift+F10，再按 Tab，再按五次向下键，再按 Enter。没有点 Checkout，没有点 Delete，也没有点 Push。

结果：菜单标题是 main。Checkout 的字色是 (136, 136, 139)。Delete 是淡红 (250, 150, 150)。菜单到 Copy Branch Name 结束，没有 Merge into current，没有 Rebase current onto this，也没有 Interactive rebase。Tab 之后高亮落在 Push to 'origin'…，底色是 (223, 223, 225)，在 y380 到 y419、x12 到 x195，没有落在 Checkout。再按五次向下键，高亮落在 Copy Branch Name，同一底色，在 y620 到 y659，没有落在 Delete。Enter 之后菜单关掉。状态栏写着 Copied to clipboard，下划线是 (34, 131, 76)，在 y774 到 y775。`xclip -selection clipboard -o` 是 main。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-current-branch-menu/row.png`、`menu.png`、`focus.png`、`copy.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十三步 · 名称不变时不能重命名 main

场景：Linux 上点侧栏 main，请求点 (80, 270)。按 Shift+F10，再按 Tab，再按四次向下键，再按 Enter。没有改名称框里的字，没有点 Rename，按 Escape。

结果：菜单标题是 main。Rename… 被标上。对话框标题是 Rename Branch。名称框仍是 main。Rename 是浅色 (120, 185, 238)，在 y421 到 y448、x525 到 x818。Escape 后对话框消失。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-rename-main/row.png`、`focus.png`、`picked.png`、`dialog.png` 和 `after.png`。没有点 Rename。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十四步 · 取消给 main 设置跟踪

场景：Linux 上点侧栏 main，请求点 (80, 270)。按 Shift+F10，再按 Tab，再按三次向下键，再按 Enter。没有改下拉框，没有点 Set tracking，按 Escape。

结果：菜单标题是 main。Tracking… 被标上。对话框标题是 Tracking — main。说明是 Current upstream: No upstream. Pick the remote branch this branch should track.。下拉框仍是 No upstream。Set tracking 是实心 (4, 133, 247)，在 y449 到 y476、x526 到 x817。Escape 后对话框消失。`git branch -vv` 仍没有上游。没有 `branch.main` 配置。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-tracking-main/row.png`、`focus.png`、`picked.png`、`dialog.png` 和 `after.png`。没有点 Set tracking。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十五步 · 空名字不能从 main 新建分支

场景：Linux 上点侧栏 main，请求点 (80, 270)。按 Shift+F10，再按 Tab，再按一次向下键，再按 Enter。没有在名称框里输入，没有点 Create，按 Escape。

结果：菜单标题是 main。New Branch… 被标上。对话框标题是 New branch from "main"。说明是 Creates a local branch at this tip; the current branch stays checked out.。名称框是空的，占位符是 feature/my-branch。Create 是浅色 (120, 185, 238)，在 y447 到 y474、x525 到 x818。Escape 后对话框消失。没有出现分支 feature/my-branch。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-newbranch-main/row.png`、`focus.png`、`picked.png`、`dialog.png` 和 `after.png`。没有点 Create。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十六步 · 取消把 main 推到 origin

场景：Linux 上点侧栏 main，请求点 (80, 270)。按 Shift+F10，再按 Tab，再按 Enter。没有点 Push，按 Escape。

结果：菜单标题是 main。Push to 'origin'… 被标上。对话框标题是 Push。说明是 Push local branch "main" to "origin"?。Push 是实心 (4, 133, 247)，在 y398 到 y425、x527 到 x817。Escape 后对话框消失。`origin/main` 仍是 `1f49f4e`。裸仓库 `/tmp/gw-fetch-origin` 的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。状态仍是原来的三行，stash 是空的。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-push-main/row.png`、`focus.png`、`dialog.png` 和 `after.png`。没有点 Push。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十七步 · 取消保存贮藏

场景：Linux 上点工具栏 Stash，请求点 (866, 27)。没有输入说明，没有按 Enter，没有点 Save Stash，按 Escape。

结果：对话框标题是 Save stash。说明是 Save your local changes to a new stash。名称框是空的，占位符是 Stash message (optional)。Stage new files 已勾上，勾选标记是 (9, 135, 247)。Save Stash 是实心 (4, 133, 247)，在 y472 到 y499、x518 到 x816。Escape 后对话框消失。`git stash list` 仍是空的。历史详情变成 No commit selected。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-stash-cancel/before.png`、`dialog.png` 和 `after.png`。没有点 Save Stash。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十八步 · 空说明时点提交没有新提交

场景：Linux 上点 Changes，请求点 (70, 140)。说明框仍是占位符 feat: your commit message here…。点浅色 Commit，请求点 (538, 723)。没有输入说明，没有按 Ctrl+Enter，没有点 Amend、Generate、Stage All 或 Unstage All。

结果：Commit 是浅色 (138, 196, 247)，在 y710 到 y737、x514 到 x563。点下去之后还是这个颜色。没有新提交。已暂存的 `.gitmodules` 和 `vendor/replay` 还在，未跟踪的 `.gitattributes` 还在。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-commit-click/before.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百四十九步 · 这次会话的操作记录是空的

场景：Linux 上点底栏 Operation history，请求点 (110, 774)。没有点记录里的任何一行。按 Escape。

结果：对话框标题是 Operation history。里面写着 No operations in this session.。Escape 后对话框消失。这次会话没有记下操作。历史详情仍是 No commit selected。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-operation-log/before.png`、`dialog.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十步 · 只剩主工作树时列表可以展开再收回

场景：Linux 上点侧栏 Worktrees，请求点 (60, 485)。展开后再点 (90, 510)。没有点切换，没有点移除。

结果：展开后只剩一行，标题是 (main) · main，路径是 /tmp/gw-wt-repo/，右侧写着 main，取样是 (45, 162, 244)。这一带没有红色移除图标。再点后列表收回，和展开前一样。`git worktree list` 仍只有 `/tmp/gw-wt-repo` 的 `eaeb70e` [main]。标签栏仍是 seed 和 linked，seed 仍选中。历史详情仍是 No commit selected。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-worktrees-only/before.png`、`open.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十一步 · 从没有服务商的提示打开设置

场景：Linux 上点 Changes，请求点 (70, 140)。点 Generate，请求点 (272, 736)。没有点 Not now，没有点 Configure 的文字。按一次 Tab，再按 Enter。设置打开后没有改语言，没有点检查更新，按 Escape。

结果：对话框标题是 AI provider not configured。说明是 This workspace has no AI provider. Would you like to configure one now?。Not now 在左边。Configure 是实心 (4, 133, 247)，在 y419 到 y446、x523 到 x821。按一次 Tab 后，变化落在 Configure 上。按 Enter 后对话框换成 Settings，左侧停在 General，UI language 和 AI language 都是 English。Escape 后设置关掉，仍停在 Changes，提交框仍是占位符 feat: your commit message here…。工作区设置仍是 `{"prompt_templates":{}}`，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。外观表仍是空的。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-configure-provider/dialog.png`、`focus.png`、`settings.png` 和 `after.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十二步 · 选提交类型只写入前缀

场景：Linux 上点 Changes，请求点 (70, 140)。点 Commit type (optional)，请求点 (323, 553)。列表向上展开后点 test，请求点 (261, 478)。没有点已经变成实心的 Commit，也没有按 Enter。

结果：展开时看得见 feat、fix、chore、docs、style、refactor、perf、test、build，说明框仍是占位符 feat: your commit message here…。点中 test 后列表关掉。下拉框仍写 Commit type (optional)。说明框变成 `test: `，右下角计数是 6 chars。Commit 变成实心 (4, 133, 247)，在 y710 到 y737、x508 到 x569。没有新提交。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-commit-type-pick/open.png` 和 `picked.png`。没有点 Commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十三步 · 删掉提交前缀后按钮回到浅色

场景：Linux 上点 Changes，请求点 (70, 140)。点 Commit type (optional)，请求点 (323, 553)，再点 test，请求点 (261, 478)。说明框变成 `test: ` 之后，点进说明框，请求点 (400, 600)，按 Ctrl+A，再按 Backspace。没有点 Commit，也没有按 Enter。

结果：删掉之前说明框是 `test: `，计数是 6 chars，Commit 是实心 (4, 133, 247)，在 y710 到 y737、x508 到 x569。删掉之后说明框回到占位符 feat: your commit message here…，Commit 回到浅色 (138, 196, 247)，位置没变。没有新提交。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-clear-prefix/filled.png` 和 `cleared.png`。没有点 Commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十四步 · 提交说明第一行超过 72 个字符

场景：Linux 上点 Changes，请求点 (70, 140)。点进说明框，请求点 (400, 600)，键入 73 个 a。没有按 Enter，没有点 Commit。

结果：说明框里是一行 73 个 a，显示时折成两行。右下角写成 73 chars (first line > 72: 73)。Commit 是实心 (4, 133, 247)，在 y710 到 y737、x508 到 x569。没有新提交。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-line-limit/long.png`。没有点 Commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十五步 · 短标题下的长正文不报第一行超长

场景：Linux 上点 Changes，请求点 (70, 140)。点进说明框，请求点 (400, 600)，键入 subject，按一次 Enter 换行，再键入 80 个 b。没有按 Ctrl+Enter，没有点 Commit。

结果：说明框第一行是 subject，第二行起是 80 个 b。框下没有字符计数，也没有 first line > 72。Commit 是实心 (4, 133, 247)，在 y710 到 y737、x508 到 x569。没有新提交。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-body-line/body.png`。没有点 Commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十六步 · 键盘滚到被裁掉的 ci 类型

场景：Linux 上点 Changes，请求点 (70, 140)。点 Commit type (optional)，请求点 (323, 553)。列表里看得见 Commit type (optional)、feat、fix、chore、docs、style、refactor、perf、test、build，看不见 ci，也没有滚动条。按 10 次向下键，再按 Enter。没有按 Ctrl+Enter，没有点 Commit。

结果：10 次向下键之后列表滚到底，右边出现滚动条，ci 被标上。Enter 确认后列表关掉。说明框变成 `ci: `，右下角计数是 4 chars。下拉框回到 Commit type (optional)。Commit 是实心 (4, 133, 247)，在 y710 到 y737、x508 到 x569。没有新提交。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-commit-ci/open.png`、`moved.png` 和 `picked.png`。没有点 Commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十七步 · 确认修订后只填上一条说明

场景：Linux 上点 Changes，请求点 (70, 140)。点下面的 Amend，请求点 (470, 736)。对话框出来后按三次 Tab，再按 Enter。没有点对话框里的 Cancel，也没有点变成实心的 Amend commit。

结果：对话框标题是 Amend the most recent commit?。说明是 This rewrites history: staged changes and the edited message will replace your last commit. The previous commit stays recoverable from the Reflog.。没有上游警告。蓝色 Amend 在 y429 到 y456、x523 到 x821。三次 Tab 再按 Enter 之后对话框消失。说明框写成 seed，边框是 (245, 205, 140)，从 x239 到 x569、y562 到 y674。右下角计数是 4 chars。原来的 Commit 变成实心的 Amend commit，颜色仍是 (4, 133, 247)，在 y710 到 y737、x470 到 x569。没有新提交，也没有改写上一条。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-amend-mode/dialog.png`、`focus.png` 和 `after.png`。没有点 Amend commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十八步 · 取消把缺失页签重新关联

场景：Linux 上右键 linked 页签，请求点 (100, 40)。点 Relink...，请求点 (150, 180)。没有改路径框，没有点文件夹图标，没有点蓝色 Relink，也没有按 Enter。按 Escape。

结果：菜单标题是 linked — missing, right-click to relink。下面是 Move Left、Move Right、Relink... 和红色 Remove。对话框标题是 Relink "/tmp/gw-wt-out/linked"。路径框预填 `/tmp/gw-wt-out/linked`。蓝色 Relink 是 (4, 133, 247)，在 y402 到 y429、x523 到 x821。Escape 后对话框消失，选中的页签仍是 seed，历史仍是 fetch-replay 和 seed。档案里 `r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。这个目录仍不存在。`repo-replay` 仍是 active、位置 0。`last_active_repo_id` 仍是 `repo-replay`，`updated_at` 仍是 1796119496。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。工作区设置仍是 `{"prompt_templates":{}}`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-relink-missing/menu.png`、`form.png` 和 `after.png`。没有点 Relink。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百五十九步 · 已经在修订时再点 Amend 只恢复说明

场景：Linux 上点 Changes，请求点 (70, 140)。点下面的 Amend，请求点 (470, 736)。按三次 Tab，再按 Enter，进入修订。点进说明框，请求点 (400, 620)，按 Ctrl+A，键入 other。没有按 Enter。再点下面的 Amend，请求点 (433, 736)。没有点实心的 Amend commit。

结果：改字之后说明框是 other，计数是 5 chars，按钮仍是实心的 Amend commit。再点 Amend 没有弹出确认框。说明框回到 seed，计数回到 4 chars。说明框边框仍是 (4, 133, 247)，从 x239 到 x569、y562 到 y674。按钮仍是实心的 Amend commit。没有新提交，也没有改写上一条。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-amend-again/dialog.png`、`edited.png` 和 `restored.png`。没有点 Amend commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十步 · 删掉修订说明后按钮回到浅色

场景：Linux 上点 Changes，请求点 (70, 140)。点下面的 Amend，请求点 (470, 736)。按三次 Tab，再按 Enter，进入修订。说明框变成 seed 之后，点进说明框，请求点 (400, 620)，按 Ctrl+A，再按 Backspace。没有点 Amend commit，也没有按 Enter。

结果：删掉之前说明框是 seed，计数是 4 chars，Amend commit 是实心 (4, 133, 247)，在 y710 到 y737、x470 到 x569。删掉之后说明框回到占位符 feat: your commit message here…，计数消失。按钮字仍是 Amend commit，颜色变成浅色 (138, 196, 247)，位置没变。没有新提交，也没有改写上一条。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-amend-empty/dialog.png`、`filled.png` 和 `cleared.png`。没有点 Amend commit。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十一步 · 点浅色的修订按钮没有改写提交

场景：Linux 上点 Changes，请求点 (70, 140)。点下面的 Amend，请求点 (470, 736)。按三次 Tab，再按 Enter，进入修订。点进说明框，请求点 (400, 620)，按 Ctrl+A，再按 Backspace。说明被清空后，点浅色 Amend commit 的填色，请求点 (500, 720)。

结果：这一点的颜色是 (138, 196, 247)。点之前和点之后两张图逐像素相同。占位符仍是 feat: your commit message here…，按钮字仍是 Amend commit，仍是浅色。没有弹出确认框。没有新提交，也没有改写上一条。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-amend-pale/before.png` 和 `clicked.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十二步 · 选中最新的恢复记录

场景：Linux 上点 Recovery，请求点 (36, 694)。列表展开后，点最上面一条，请求点 (90, 694)。

结果：这一行是 Operation，时间是 12/1/2026, 2:00:35 AM，选中色盖住整行。它下面仍是 1:56:53 AM 的 Operation，再下面是 Initial commit，时间是 11/30/2026, 6:56:46 PM。详情写着 Operation ·，说明是空的。Recovery branch、Reset branch here 和 AI explain 都露出来了，没有点它们。没有弹出确认框。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-recovery-tip/open.png` 和 `selected.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十三步 · 给已在 HEAD 里的 README.md 看 Blame

场景：Linux 上点 History 里的 seed，请求点 (300, 149)。详情是 README.md，差异是 +1 -0，新增行是 seed。点 Blame，请求点 (1117, 493)。再点 Back to diff，请求点 (1148, 493)。没有点 Unstage、Stage、Commit，也没有点 More actions。

结果：Blame 标题是 README.md，右边是 Back to diff。这一行是蓝色的 `eaeb70e`、作者 Replay、行号 1、内容 seed。`git show HEAD:README.md` 也是 seed。点回去之后，画面和点 Blame 之前逐像素相同，新增行 seed 还在。没有红字。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-history-readme-blame/seed.png`、`blame.png` 和 `returned.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十四步 · 预览 seed 的解释提示

场景：Linux 上点 History 里的 seed，请求点 (300, 149)。再点 Preview prompt，请求点 (963, 444)。在用户消息里向下滚动。没有点 Cancel，也没有点 Explain。按 Escape。

结果：对话框标题是 Preview prompt。说明是 Prepared on this device. Your provider receives the two messages shown below。系统消息要求解释提交，并写着 Always respond in English。用户消息是 Commit message: seed，Changed files 里是 README.md (+1 -0)。打开时能看见 `--- a/README.md`，下一行被裁掉。向下滚动后看见 `+++ b/README.md`、`@@ -0,0 +1,1 @@` 和 `+seed`。对话框只有 Cancel，没有发送按钮。Escape 后对话框消失，Preview prompt 留下一圈蓝边。详情仍是 seed，日期是 Nov 30, 2026, 06:56 PM，旁边仍有 main、recovery-eaeb70e、replay-wt 和 origin/replay-wt。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-preview-seed/dialog.png`、`scrolled.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十五步 · 解释 seed 时没有服务商

场景：Linux 上点 History 里的 seed，请求点 (300, 149)。再点 Explain，请求点 (1049, 444)。没有点 Regenerate，没有点 Copy，也没有点 Cancel。按 Escape。

结果：对话框标题是 Explain: seed。说明是 What this commit changed, in plain language. AI advice only — nothing is applied。红字是 No AI provider is configured for this workspace。Regenerate 和 Cancel 是深色描边，Copy 是浅色。Escape 后对话框消失，Explain 留下一圈蓝边，大约在 x1021 到 x1077、y404 到 y431。详情仍是 README.md，新增行是 seed。工作区设置仍是 `{"prompt_templates":{}}`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。没有 CHERRY_PICK_HEAD。截图在 `linux-explain-seed/dialog.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十六步 · 单击另一条本地分支只选中它

场景：Linux 上侧栏 LOCAL 里 main 正被选中，并标着 HEAD。单击 replay-wt，请求点 (90, 340)。只点一次。没有点切换确认，也没有双击。

结果：点之前选中色在 main，从 y246 到 y285。点之后选中色移到 replay-wt，从 y310 到 y349，这一行下面写出 `eaeb70e · 20h ago`，没有 HEAD 标记。main 仍标着 HEAD。历史定位到这条分支的提交 seed，详情仍是 README.md，新增行是 seed。没有弹出切换确认。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-branch-select/before.png` 和 `selected.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十七步 · 收起子模块列表再展开

场景：Linux 上侧栏 Submodules 正展开，下面是 vendor/replay，旁边有 Update 和 Deinit。点标题，请求点 (40, 532)。再点同一处。没有点 Update，没有点 Deinit，没有点 Add submodule。

结果：点之前能看见 vendor/replay、绿色勾、短号 e0ded9d、Update、Deinit 和 Add submodule。点一次后这几项都消失，下面直接是 Remotes 和 Recovery。再点一次后，画面和点之前逐像素相同，vendor/replay 那一行回来。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay，前面有一个空格。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。截图在 `linux-sub-fold/open.png`、`folded.png` 和 `opened.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十八步 · 展开远端列表再收回

场景：Linux 上侧栏 Remotes 是收起的。点标题，请求点 (50, 645)。再点同一处。没有右键，没有点 Fetch、Edit 或 Remove。

结果：展开后看见 origin，下面的地址是 `/tmp/gw-fetch-origin`。没有菜单，也没有获取。再点一次后，画面和点之前逐像素相同，origin 那一行收起来。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-remote-fold/before.png`、`open.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百六十九步 · 展开仓库健康再收回

场景：Linux 上侧栏 Repo health 是收起的，摘要是 3 changed。点标题，请求点 (70, 186)。再点同一处。没有点展开后的任何一行。

结果：展开后六行是 Unpushed no upstream、Conflict residue None、Dirty files 3、Stale branches none (30 days)、Large files none (>1 MB)、Branches / tags 3 / 0。`git status` 是 3 个未提交文件，`git branch` 是 3 条，`git tag` 是空的。再点一次后，画面和点之前逐像素相同，六行收起来，摘要仍是 3 changed。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-health-fold/before.png`、`open.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十步 · 悬停短提交号看到完整哈希

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 seed，请求点 (300, 149)。指针停在详情里的短提交号 `eaeb70e` 上，请求点 (270, 458)。再把指针移到空白处。没有点这个短提交号，也没有点 Use as comparison base。

结果：悬停提示是 `eaeb70e3c5248fdd876fa3b3c60d60080ecad717`，和 `git rev-parse HEAD` 相同。指针移开后，画面和停上去之前逐像素相同，提示消失。详情仍是 seed，变更文件仍是 README.md。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-sha-hover/before.png`、`hover.png` 和 `away.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十一步 · 悬停作者名看到邮箱

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History。点 seed，请求点 (300, 149)。指针停在详情里的作者 Replay 上，请求点 (310, 458)。再把指针移到空白处。没有点作者名，也没有点短提交号。

结果：悬停提示是 `replay@example.com`，和 `git log -1` 的作者邮箱相同。指针移开后，画面和停上去之前逐像素相同，提示消失。详情仍是 seed，变更文件仍是 README.md。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。`git remote -v` 仍只有 origin，取和推都是 `/tmp/gw-fetch-origin`。FETCH_HEAD 仍是 `1f49f4e` 的 main 和 `eaeb70e` 的 replay-wt，两条都是 not-for-merge。`origin/main` 仍是 `1f49f4e`。裸仓库的 main 也仍是 `1f49f4e`。`origin/replay-wt` 仍是 `eaeb70e`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-author-tip/before.png`、`hover.png` 和 `away.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十二步 · 悬停未跟踪文件的问号看到 Stage

场景：回放仓库 `/tmp/gw-wt-repo` 打开后点 Changes，请求点 (60, 138)。未暂存组里是 `.gitattributes`，左边是问号。指针停在这个问号上，请求点 (262, 156)。再把指针移到空白处。没有点问号，没有点 Stage All，也没有点 More。

结果：悬停提示是 Stage。指针移开后，画面和停上去之前逐像素相同，提示消失。这一行仍是问号，`.gitattributes` 仍是未跟踪，没有进入暂存区。`.gitmodules` 和 `vendor/replay` 仍标着 A。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-stage-letter/before.png`、`hover.png` 和 `away.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十三步 · 方向键在已暂存文件之间移动

场景：回放仓库 `/tmp/gw-wt-repo` 打开后点 Changes，请求点 (60, 138)。点已暂存的 `.gitmodules` 文件名，请求点 (340, 354)，没有点左边的 A。再按向下键，再按向上键。没有点 Unstage，没有点 Unstage All。

结果：点中之后高亮在 `.gitmodules`，标题是 STAGED +3 -0，三行新增是 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src`。向下键之后高亮落到 `vendor/replay`，标题变成 STAGED +1 -0，新增行是 `Subproject commit e0ded9d0eabb07dd7628cd4dc95a74e4cfef478e`。向上键之后高亮回到 `.gitmodules`，差异区和点下去之前逐像素相同。这一行多出键盘焦点框，大约在 y325 到 y356。两条仍标着 A。`.gitattributes` 仍是问号。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-staged-down/gitmodules.png`、`down.png` 和 `up.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十四步 · Tab 把焦点移到暂存字母上但不取消暂存

场景：回放仓库 `/tmp/gw-wt-repo` 打开后点 Changes，请求点 (60, 138)。点已暂存的 `.gitmodules` 文件名，请求点 (340, 354)，没有点左边的 A。按 Tab。没有按 Enter，也没有按 Space。再按 Shift+Tab。没有点 Unstage，没有点 Unstage All。

结果：Tab 之后焦点框落到这一行左边的 A 上，大约在 x246 到 x265、y331 到 y350。差异仍是 `.gitmodules`，STAGED +3 -0，三行新增还是 `[submodule "vendor/replay"]`、`path = vendor/replay`、`url = file:///tmp/gw-sub-src`。Shift+Tab 之后焦点回到这一行，上下边大约在 y325 和 y356。两条仍标着 A，`.gitattributes` 仍是问号。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-tab-letter/before.png`、`tab.png` 和 `back.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十五步 · 单击另一条提交只选中它

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有选中提交。点 fetch-replay，请求点 (300, 132)。再点 seed，请求点 (300, 149)。只点了一次，没有双击，也没有点 Checkout Commit。

结果：第一次点之后，高亮在 y91 到 y118。详情标题是 fetch-replay，短提交号是 `1f49f4e`，作者 Replay，变更文件是 0，差异写着 No file changes in this commit。没有弹出检出确认。比较按钮仍是 Compare to selected commit，没有带上提交号。再点 seed 之后，高亮回到 y119 到 y146。详情标题回到 seed，变更文件是 1，文件是 README.md。侧栏 main 仍标着 HEAD。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-hist-click/before.png`、`other.png` 和 `seed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十六步 · 清空搜索但不定位提交

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有选中提交。点 Search commits，请求点 (1051, 95)，键入 seed。按 Ctrl+A，再按 Backspace。没有按 Enter，没有点结果行。再按 Escape。

结果：键入之后结果行是 `eaeb70e seed`，下面写着 Searched 2 of 2 commits。清空之后对话框还在，标题仍是 Search commits。输入框回到占位符 Commit message, author or SHA，结果行和 Searched 2 of 2 commits 都消失。Escape 后对话框消失，历史仍没有选中提交。没有弹出检出确认。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-search-clear/typed.png`、`cleared.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十七步 · Tab 把焦点移到搜索结果但不定位

场景：回放仓库 `/tmp/gw-wt-repo` 打开时停在 History，没有选中提交。点 Search commits，请求点 (1051, 95)，键入 seed。按一次 Tab。没有按 Enter，没有点结果行。再按 Escape。

结果：键入之后结果行是 `eaeb70e seed`，下面写着 Searched 2 of 2 commits，蓝框在输入框上。Tab 之后蓝框落到这一行，范围是 x296 到 x901、y388 到 y415。对话框还在，查询仍是 seed。Escape 后对话框消失，历史仍没有选中提交。没有弹出检出确认。HEAD 仍是 main 的 `eaeb70e`，最近提交仍是 seed。HEAD 的 reflog 仍是 3 条，第一条仍是 `eaeb70e`，第二条仍是 `bc652f7`。本地分支仍是 main、recovery-eaeb70e、replay-wt，三条都指向 `eaeb70e`，都没有上游。stash 是空的。档案里仍只有 `ws-replay`，名字仍是 Replay，`updated_at` 仍是 1796119496，`last_active_repo_id` 仍是 `repo-replay`。工作区设置仍是 `{"prompt_templates":{}}`。`repo-replay` 仍是 active、位置 0，`r-18ece9fe86ad1ad7` 仍是 missing、位置 1，路径仍是 `/tmp/gw-wt-out/linked`，`missing_at` 仍是 1796099843。`workspace_history` 仍是 visit 7、`ws-replay`、`repo-replay`。状态仍是原来的三行。没有 `.gitignore`。`git tag` 仍是空的。`git submodule status` 仍是 `e0ded9d` 的 vendor/replay。截图在 `linux-search-tab/typed.png`、`tab.png` 和 `closed.png`。没有点 Check for updates，没有改仓库文件，没有回复 Bugbot。

## 第六百七十八步 · Worktrees 跳过同一检出的缺失条目

Linux 使用独立预览档案与 Beacon 夹具。工作区先登记未创建的别名路径为 `Stale Alias`，再登记已有的 linked worktree 为 `Live Checkout`。选择工作区后创建指向 linked worktree 的符号链接，使两条路径解析到同一检出目录。此时较早的别名标签仍显示缺失圆点。[切换前的缺失标记](linux-worktree-same-checkout/gpui-same-path-still-missing.png)

点击侧栏 Worktrees 的切换按钮后，`Live Checkout` 成为活动标签，状态栏显示 `review-proof`，预览档案记录的仓库 ID 为 `live-checkout`。工作区条目的顺序、数量和缺失状态一致。两棵工作树的 HEAD、状态、refs、worktree 列表以及稳定版数据库校验值一致。此回放覆盖 GPUI 对已有条目的选择，Tauri 对照由平台验收另行核对。[切换按钮](linux-worktree-same-checkout/gpui-switch-action.png) · [切换后](linux-worktree-same-checkout/gpui-after-switch.png) · [回放数据](linux-worktree-same-checkout/result.json)

本轮补齐了两种语言的 WebView 偏好导出错误文案，语言一致性检查和 Linux `make check` 通过。GPUI 构建和 124 项 GPUI 测试通过。

## 第六百七十九步 · SSH Keys 的加载、重试和移除

Linux X11 分别用独立的真实 OpenSSH agent 回放 Tauri v0.12.2 和 GPUI。进入 Settings → SSH Keys 时显示 agent 正在运行但列表为空。从终端加载一条临时身份后，离开再回到 SSH Keys，两端均刷新列表。添加第二条身份时先填其 `.pub` 路径，两端均显示需要私钥的错误，表单保留，agent 中原有身份仍在。将同一输入改成私钥路径并按 Enter 后，两端均关闭表单并显示新行。[原版添加错误](linux-ssh-agent-key-lifecycle/tauri-public-error.png) · [GPUI 添加错误](linux-ssh-agent-key-lifecycle/gpui-public-error.png) · [原版加载](linux-ssh-agent-key-lifecycle/tauri-loaded.png) · [GPUI 加载](linux-ssh-agent-key-lifecycle/gpui-loaded.png)

点击第二条身份的移除按钮后，分别用 `ssh-add -l` 核对另一条身份仍在。四个临时密钥文件的校验值一致。两端对只有注释、没有路径的身份显示不同，原版显示指纹，GPUI 同时显示注释与指纹并禁用移除。本次移除回放使用带路径的条目。Windows 的启动服务按钮和 macOS 系统菜单仍待实机验收。[原版移除](linux-ssh-agent-key-lifecycle/tauri-removed.png) · [GPUI 移除](linux-ssh-agent-key-lifecycle/gpui-removed.png) · [回放数据和二进制校验值](linux-ssh-agent-key-lifecycle/result.json)

Linux `make check` 通过。

## 第六百八十步 · 从 Workspace 菜单打开 AI 设置

窗口菜单和 macOS 原生菜单的 Workspace → AI 使用原版文案和顺序。选定工作区后直接打开现有 Settings 的 AI provider 分区。通用设置入口继续打开 General。原生菜单构造测试覆盖没有工作区时禁用和选中时派发工作区 AI 动作。[动作路由](../../../src-gpui/src/main.rs) · [菜单](../../../src-gpui/src/workspace_edit.rs)

Linux 双端回放通过无工作区时禁用，依次打开 GPUI Replay 和 Observatory 的 AI 设置，以及普通设置快捷键打开 General。两套工作区设置 JSON 在打开和取消后保持一致。原版使用独立弹窗，GPUI 使用现有设置侧栏。macOS AppKit 菜单实机和已有模态时的派发行为仍待对照。[原版入口](linux-workspace-ai-menu/tauri-disabled.png) · [GPUI 入口](linux-workspace-ai-menu/gpui-disabled.png) · [原版 Observatory](linux-workspace-ai-menu/tauri-observatory.png) · [GPUI Observatory](linux-workspace-ai-menu/gpui-observatory.png) · [回放数据](linux-workspace-ai-menu/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 125 项 GPUI 测试通过。

## 第六百八十一步 · detached HEAD 的 Branch 菜单

窗口菜单和 macOS 原生菜单共用 Branch 动作的可用状态。detached HEAD 时 New、Pull、Push、Preview PR description prompt 和 PR 禁用。New 与 PR 的动作回调再次校验仓库状态。History 中从指定提交创建分支的入口沿用提交菜单的逻辑。macOS 构造测试核对五个菜单项以及 PR 项的启用状态。[Branch 菜单](../../../src-gpui/src/pr_dialog.rs) · [仓库状态](../../../src-gpui/src/repository.rs)

Linux 双端回放在 detached 的 Beacon 分别点击五个菜单项，均未打开对话框。切换到 Atlas 的 main 后，PR 提示词预览窗口可以打开。本场景验收菜单派发，预览内容的生成另有回放。两个仓库的 HEAD、refs 与工作区设置均未改动。macOS AppKit 菜单仍待实机对照。[原版菜单](linux-detached-branch-menu/tauri-detached.png) · [GPUI 菜单](linux-detached-branch-menu/gpui-detached.png) · [原版预览](linux-detached-branch-menu/tauri-attached-preview.png) · [GPUI 预览](linux-detached-branch-menu/gpui-attached-preview.png) · [回放数据](linux-detached-branch-menu/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 126 项 GPUI 测试通过。

## 第六百八十二步 · macOS 原生 Edit 菜单

按 Tauri 原生菜单的顺序恢复 Edit。该菜单位于应用菜单与 Workspace 之间，包含 Undo、Redo、分隔线、Cut、Copy、Paste 和 Select All。每项绑定 GPUI Kit 输入控件已有的动作，并保留对应的 AppKit 编辑角色。只读目录也提供 Edit，工作台菜单重建继续更新翻译后的标题。[原版菜单规格](../../../src/lib/nativeMenuBuild.ts) · [GPUI 菜单构造](../../../src-gpui/src/workspace_edit.rs)

Linux 上的构造测试验证菜单顺序、重建后无重复项、只读目录中的 Edit 及六项动作类型。点击原生菜单、焦点、剪贴板和快捷键的实际行为仍需在 macOS 上对照。Window 和应用菜单的系统动作继续纳入原生菜单验收。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 127 项 GPUI 测试通过。

## 第六百八十三步 · macOS 应用菜单和 Window 动作

原生菜单按 Tauri 规格生成 GitWave、Edit、工作台菜单和 Window。应用菜单接入 Hide GitWave、Hide Others、Show All 和 Quit GitWave。Quit 与 ⌘Q 使用工作台已有的未提交改动确认入口。没有活动窗口时，About、Settings、检查更新和 Quit 仍可使用现有工作台窗口。Window 接入 Minimize、Zoom、全屏切换和 Bring All to Front。新增 ⌘H、⌥⌘H、⌘M 和 ⌃⌘F 键位。只读目录也保留应用、Edit 与 Window 菜单。[原版菜单规格](../../../src/lib/nativeMenuBuild.ts) · [GPUI 菜单构造](../../../src-gpui/src/workspace_edit.rs)

Linux 构造测试核对菜单顺序、分隔线、系统动作的绑定类型和 Quit 守卫。GPUI 的 AppKit 后端按英文 Window 标题登记系统窗口列表。中文菜单仍显示「窗口」，系统列表的登记列入 Kit 适配验收。AppKit 点击、最小化后的焦点恢复、全屏文案和快捷键仍需在 macOS 实机对照。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 128 项 GPUI 测试通过。

## 第六百八十四步 · Windows ssh-agent 启动等待状态

Settings → SSH Keys 在发出 Windows 服务启动请求前进入等待状态，立即禁用启动按钮。当前设置对话框内切换分区并返回时，原启动请求和轮询继续，普通列表刷新不会解除等待。等待期间暂缓添加和移除密钥，由启动轮询刷新列表。启动调用返回错误时恢复按钮、显示原有错误文案并重新检查 agent。调用成功后继续轮询，服务就绪或达到重试上限时结束等待。[设置动作](../../../src-gpui/src/ssh_keys.rs) · [回归测试](../../../src-gpui/src/ssh_keys_tests.rs)

Linux 单元测试覆盖正在处理请求时的重复启动，以及服务就绪或重试到期时停止轮询。真实 UAC 的接受、拒绝、超时提示和 Windows 服务状态仍待实机验收。

Linux 真实 agent 回归验证密钥加载、误选公钥后重试和按项移除，另一条身份和密钥文件均保留。`make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## GPUI 预览的 Rust 版本要求

GPUI Kit 0.12.0 锁定的 `gpui-pre-macros` 使用 `str::trim_prefix`，Rust 1.100.0 才稳定该 API。Rust 1.99.0 的单行编译探针复现 `E0658`。GPUI crate 现声明 `rust-version = "1.100"`，同一旧工具链运行 Cargo 时会直接报告最低版本。README 提供 stable 更新命令，运行和构建示例使用 `cargo +stable`。[GPUI manifest](../../../src-gpui/Cargo.toml) · [运行说明](../../native-build.md)

Rust 1.100.1 上 GPUI 构建与 129 项测试通过。

## 第六百八十五步 · Repository 菜单 Fetch 的认证取消与重试

Linux X11 使用独立的临时工作区和本机回环 Git HTTP 远端，对照 Tauri v0.12.2 与 GPUI `--preview-profile`。两端均在没有活动仓库时禁用 Fetch。服务端扣住首次响应期间，再点菜单中的 Fetch 没有发出第二个请求。[原版禁用](linux-repository-menu-fetch/tauri-no-repo-menu.png) · [GPUI 禁用](linux-repository-menu-fetch/gpui-no-repo-menu.png) · [原版传输中](linux-repository-menu-fetch/tauri-busy-fetch-menu.png) · [GPUI 传输中](linux-repository-menu-fetch/gpui-busy-fetch-menu.png)

远端返回 401 后，两端均打开凭证框，空表单按 Enter 不发请求，按 Escape 后操作历史记录一次取消。重新从同一菜单发起 Fetch，取消勾选保存选项并填入一次性测试凭证，遮罩显示令牌，远端接受请求。两端的操作历史均新增一次成功，Atlas 的 `origin/main` 前进一条提交。Atlas 的 HEAD、索引、工作树内容与状态、Beacon 的 refs 以及 GPUI 回放使用的稳定版数据库校验值均未改变。[原版操作历史](linux-repository-menu-fetch/tauri-succeeded-history.png) · [GPUI 操作历史](linux-repository-menu-fetch/gpui-succeeded-history.png) · [请求与校验结果](linux-repository-menu-fetch/result.json)

Linux `make check` 通过。F1 的 Windows ssh-agent 服务启动和 macOS 系统菜单仍待实机验收。

## 第六百八十六步 · 同一检出路径的 Tauri 对照

使用与第六百七十八步相同的 Linux Beacon 夹具回放 Tauri v0.12.2。打开工作区时 `Stale Alias` 的目录还不存在，标签显示缺失圆点。补建指向 `Live Checkout` 所用检出的符号链接后，两条路径解析到同一检出目录，此时原版界面仍显示缺失圆点。从 Beacon 的侧栏 Worktrees 点击切换，两端都打开了 `review-proof`。原版新增并切到 `linked-checkout` 标签，工作区从四个条目变为五个，并在刷新时将 `Stale Alias` 标为有效。GPUI 按 F1 的验收目标切到工作区已有的 `Live Checkout`，保留四个条目和缺失条目的原状态。两端回放前后的 Git HEAD、refs、worktree 列表和状态一致。[原版切换前](linux-worktree-same-checkout/tauri-same-path-still-missing.png) · [原版切换按钮](linux-worktree-same-checkout/tauri-switch-action.png) · [原版切换后](linux-worktree-same-checkout/tauri-after-switch.png) · [GPUI 切换后](linux-worktree-same-checkout/gpui-after-switch.png) · [原版回放数据](linux-worktree-same-checkout/tauri-result.json) · [GPUI 回放数据](linux-worktree-same-checkout/result.json)

Linux `make check` 通过。

## 第六百八十七步 · 子模块折叠与标题栏添加入口

GPUI 侧栏的子模块分组在空状态和已有条目时都可以折叠。标题右侧独立的 `+` 打开原有表单。从折叠状态点击会展开并聚焦 URL 输入框。折叠时隐藏表单，重新打开时保留输入草稿。[空状态](linux-submodule-disclosure/empty-expanded.png) · [折叠状态](linux-submodule-disclosure/empty-collapsed.png) · [添加表单](linux-submodule-disclosure/add-from-collapsed.png)

Linux X11 的隔离预览回放验证了空状态的折叠、从 `+` 打开表单、草稿保留和取消。使用本地夹具添加子模块后列表刷新，分组可再次折叠和展开。取消时工作树干净。添加时只暂存 `.gitmodules` 和子模块路径，HEAD 和稳定版数据库保持一致。[添加后](linux-submodule-disclosure/populated-expanded.png) · [回放结果](linux-submodule-disclosure/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百八十八步 · F1 实机回放准备

在 `18f9e416` 的 Linux 环境复跑了 4 项原生菜单构造测试和 4 项 SSH Keys 状态测试，全部通过。交接文档增加两端的回放起点和核对项，涵盖 Windows UAC 的拒绝、接受及服务未就绪，以及 macOS 输入焦点、菜单派发、窗口列表和退出确认。两项仍待各自系统的桌面对照。[回放步骤](handoff.md#f1-实机回放)

Linux `make check` 通过。

## 第六百八十九步 · Linux WebView 偏好迁移

D1 的 Linux 桌面回放从已发布的 Tauri v0.12.2 开始。在隔离档案里选择 Atlas，再预置外观与刷新等测试值。已发布版启动后没有生成迁移文件。带导出功能的 Tauri 过渡构建读取同一 WebView 档案，导出 12 项允许的偏好并排除测试夹带的键。过渡构建使用独立临时文件发布导出。旧临时路径链接到测试用稳定版数据库时，导出成功且 SQLite 完整性检查通过。Unix 文件身份检查使用元数据，保留 SQLite 已持有的文件锁。[已发布版](linux-webview-preference-migration/legacy-atlas.png) · [Tauri 过渡构建](linux-webview-preference-migration/tauri-export.png)

GPUI 使用稳定版目录的 SQLite 副本启动，显示 Atlas 的 History 和深色 Tide。预览库记录外部编辑器、分栏、字号、自动刷新和自动更新值。切换到 Beacon 后保留旧导出，重启仍进入 Beacon。稳定版数据库、原始副本与导出文件在 GPUI 测试期间的校验值保持一致。[恢复 Atlas](linux-webview-preference-migration/gpui-imported-history.png) · [重启保留 Beacon](linux-webview-preference-migration/gpui-kept-new-selection.png) · [回放结果](linux-webview-preference-migration/result.json)

Windows、macOS 使用各自系统数据目录的迁移仍待验收。F1 的 Windows UAC 和 macOS 菜单继续保留为实机待验收项。

Linux `make check`、Tauri 过渡构建、GPUI 构建与 129 项 GPUI 测试通过。

## 第六百九十步 · Linux release DEB 升级和回退

在 Debian 13 amd64 的隔离 dpkg 根中，使用第二百二十一步保留的 release DEB 和 `0a1b4212` 的新 release 构建。两份包的二进制校验值不同。为无 root 的回放调整归档所有权，并将新包的测试版本设为 `0.12.2~gpui2`。dpkg 启用依赖检查，使用宿主已安装的依赖版本，回放没有写入宿主的包数据库。[旧包来源](linux-release-deb/result.json) · [依赖版本和二进制校验值](linux-release-deb-upgrade/result.json)

安装 `gpui1` 后在桌面选择 Atlas。将 `gpui2` 解包并停在 `install ok unpacked`，再单独配置，状态变为 `install ok installed`。打开新版仍进入 Atlas，改选 Beacon 后装回 `gpui1`，核对旧二进制校验值恢复，启动后显示 Beacon。卸载移除了应用与桌面入口，预览档案仍保留 Beacon 并通过 SQLite `quick_check`。测试仓库的 HEAD、refs、索引与状态、工作区条目、稳定版数据库与副本保持一致。[升级前](linux-release-deb-upgrade/before-upgrade.png) · [升级后](linux-release-deb-upgrade/after-upgrade.png) · [新版切换到 Beacon](linux-release-deb-upgrade/latest-selected-beacon.png) · [回退后](linux-release-deb-upgrade/after-rollback.png)

Linux `make check` 和 GPUI release 构建通过。D2 仍需系统级签名发行包的升级与回退，以及 macOS、Windows 实机对照。

## 第六百九十一步 · Repository 菜单图标与宽度

Repository 窗口菜单使用 Tauri v0.12.2 对应的七枚 Lucide 图标，尺寸为 14 px。Linux X11 的空工作台截图在相同缩放下测得两端菜单的内宽均为 178 px，外框宽约 180 px。逐行核对了 Init、Clone、Add、Fetch、LFS、Hooks、New worktree。行中心间距仍为 Tauri 约 38 px、GPUI 约 28 px，继续留在 U1。[原版菜单](linux-repository-menu-fetch/tauri-no-repo-menu.png) · [对齐前](linux-repository-menu-fetch/gpui-no-repo-menu.png) · [对齐后](linux-repository-menu-style/gpui-no-repo-menu.png)

用临时 HTTP Git 远端复跑 Fetch。没有仓库和传输进行中时 Fetch 禁用，取消认证后从同一菜单重试成功。操作历史各记录一次取消和一次成功，本地 HEAD、索引、工作树和稳定数据库均保持原样。[传输中的菜单](linux-repository-menu-style/gpui-busy-fetch-menu.png) · [操作历史](linux-repository-menu-style/gpui-succeeded-history.png) · [测量和回放数据](linux-repository-menu-style/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十二步 · Repository 菜单行距和键盘回放

GPUI 窗口内的 Repository 菜单使用 GPUI Kit 的自定义行内容，将七行内容高度统一为 36 px。Linux X11 回放测得相邻图标中心的间距约 38 px，与 Tauri v0.12.2 一致。菜单内宽仍为 178 px，保留七个图标和各行无障碍名称。[原版截图](linux-repository-menu-fetch/tauri-no-repo-menu.png) · [GPUI 截图](linux-repository-menu-spacing/gpui-no-repo-menu.png)

Fetch 的 HTTP 回放验证了鼠标发起、Esc 取消和键盘重试。传输期间按方向键从 Add 跳过禁用的 Fetch，到达 LFS，测试远端未收到重复请求。取消认证后用方向键选择 Fetch 并按 Enter，凭证重试成功。原版和 GPUI 的菜单弹出位置和其余样式继续按 U1 核对。[跳过禁用项](linux-repository-menu-spacing/gpui-busy-fetch-keyboard-selection.png) · [键盘选中 Fetch](linux-repository-menu-spacing/gpui-fetch-after-cancel-keyboard-selection.png) · [测量和回放数据](linux-repository-menu-spacing/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十三步 · Repository 菜单弹出位置

GPUI 窗口菜单使用 GPUI Kit 的 Popover 设置标题按钮高度和弹出间隔。Linux X11 测得按钮高 28 px，菜单上缘与按钮下缘相距 6 px，均与 Tauri v0.12.2 一致。原 GPUI 分别为 24 px 和 4 px。窗口内仍通过 PopupMenu 派发各项动作，关闭时释放菜单，重开时重新计算可用状态。[原版](linux-repository-menu-fetch/tauri-no-repo-menu.png) · [GPUI](linux-repository-menu-position/gpui-no-repo-menu.png)

桌面回放通过 Esc 关闭、Enter 重新打开和点击菜单外关闭。继续用临时 Git HTTP 远端验证传输期间跳过禁用的 Fetch，认证取消后通过键盘发起 Fetch 并重试成功。稳定版数据库、工作树和索引均保持一致。菜单的选中背景和阴影继续列在 U1。[键盘重新打开](linux-repository-menu-position/gpui-keyboard-reopened-menu.png) · [点击外部关闭](linux-repository-menu-position/gpui-outside-dismissed-menu.png) · [测量与回放结果](linux-repository-menu-position/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十四步 · Repository 标题按钮配色

Repository 标题按钮在悬停和菜单打开时使用抬起色和主文字色，关闭后恢复画布背景和次文字色。Linux X11 用 Tauri v0.12.2 和 GPUI 对照默认浅色、浅色 Tide。菜单打开后移开指针，两端默认浅色均测得底色 `#f4f4f5`、字色 `#1b1b1d`，浅色 Tide 均为 `#eef1f4`、`#1b2228`。悬停、静止和 Esc 关闭后的采样也一致。[原版默认浅色](linux-repository-menu-trigger-colors/native-blue-tauri-open.png) · [GPUI 默认浅色](linux-repository-menu-trigger-colors/native-blue-gpui-open.png) · [原版 Tide](linux-repository-menu-trigger-colors/tide-tauri-open.png) · [GPUI Tide](linux-repository-menu-trigger-colors/tide-gpui-open.png)

桌面回放继续通过 Esc 后键盘重开、点击外部关闭、跳过传输中的 Fetch 和认证重试。菜单本身的阴影还在 U1 的对齐范围。[取样和回放结果](linux-repository-menu-trigger-colors/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十五步 · Repository 菜单阴影和边框

对 Repository 菜单单独绘制 Tauri v0.12.2 成品所用的双层阴影，并在菜单内容外绘制 1 px 边框。Linux X11 的默认浅色、浅色 Tide、默认深色回放中，底边框颜色逐通道一致。以各自菜单底边为基准，外部采样点的阴影明暗差在浅色下最多 4 个 RGB 等级，默认深色最多 1 个。菜单内容底边在 GPUI 中仍比原版高 12 px，圆角和上下留白继续列入 U1。[默认浅色](linux-repository-menu-shadow/native-blue-gpui-open.png) · [浅色 Tide](linux-repository-menu-shadow/tide-gpui-open.png) · [默认深色](linux-repository-menu-shadow/dark-native-blue-gpui-open.png) · [两端测量](linux-repository-menu-shadow/result.json)

本轮在确认弹层完整显示后重新取样，补上前一步的 Tauri 展开状态截图。移开指针后标题仍使用主文字色，按 Esc 关闭后恢复次文字色。鼠标点击打开的初始帧字色，仍需与原版核对。Fetch 的禁用、键盘重试、Esc 与外部点击关闭均通过。[原版浅色实测](linux-repository-menu-shadow/native-blue-tauri-open.png) · [原版 Tide 实测](linux-repository-menu-shadow/tide-tauri-open.png) · [原版深色实测](linux-repository-menu-shadow/dark-native-blue-tauri-open.png)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十六步 · Repository 菜单留白和圆角

给菜单的内容区上下各补 6 px，圆角按内侧 7 px 与外侧 1 px 描边绘制。Linux X11 在默认浅色、浅色 Tide、默认深色下，Tauri v0.12.2 与 GPUI 的菜单填充区都从第 40 行像素到第 323 行像素，左上角完全填充点的相对缩进一致。行中心间距仍约 38 px。[原版](linux-repository-menu-insets/tauri-open.png) · [GPUI](linux-repository-menu-insets/gpui-open.png) · [测量](linux-repository-menu-insets/result.json)

两端点击上方或下方留白时菜单继续打开。鼠标或键盘派发 Fetch、跳过禁用项、认证重试、Esc 和点击菜单外关闭均通过。鼠标点击打开后的首帧标题字色继续纳入 U1。[点击上方留白](linux-repository-menu-insets/gpui-top-padding-click.png) · [点击下方留白](linux-repository-menu-insets/gpui-bottom-padding-click.png)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十七步 · Repository 菜单打开时的标题字色

标题按钮直接使用 GPUI Kit 传入的菜单打开状态来计算字色。展开时在按钮首次绘制就选用主文字色，关闭时恢复次文字色。Linux X11 回放在首次捕获到菜单完整可见的画面时取样，期间指针仍在标题按钮上。默认浅色、浅色 Tide 和默认深色均达到主文字色取样范围，移动指针前后字色一致。Tauri 截图中的最实色字形像素与 GPUI 相差 4 个 RGB 等级。[原版开启](linux-repository-menu-opening-text/native-blue-tauri-open.png) · [GPUI 默认](linux-repository-menu-opening-text/native-blue-gpui-open.png) · [GPUI Tide](linux-repository-menu-opening-text/tide-gpui-open.png) · [GPUI 深色](linux-repository-menu-opening-text/dark-native-blue-gpui-open.png) · [取样记录](linux-repository-menu-opening-text/result.json)

上下留白点击、Esc 与外部点击关闭、Enter 重开、禁用中跳过 Fetch 和认证重试均通过。Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十八步 · File、Workspace 和 Branch 菜单图标

按 Tauri v0.12.2 基准为三个 GPUI 菜单的 15 项操作配上 14 px 图标。静态复核确认 14 种图标的 SVG 路径一致，菜单排序、禁用条件与 Settings 快捷键均保持原有行为。[Tauri File](linux-app-menu-icons/tauri-file-menu.png) · [GPUI File](linux-app-menu-icons/gpui-file-menu.png) · [Tauri Workspace](linux-app-menu-icons/tauri-workspace-menu.png) · [GPUI Workspace](linux-app-menu-icons/gpui-workspace-menu.png)

Linux X11 双端回放打开了 About，并验证无 Workspace 时禁用 Workspace AI、选中不同 Workspace 后直接进入 AI 设置，以及使用快捷键进入 General。GPUI 在 detached HEAD 时禁用 Branch 的全部五项操作，切回有分支的仓库后可打开本地 PR 预览。[GPUI Branch](linux-app-menu-icons/gpui-branch-detached.png) · [回放结果](linux-app-menu-icons/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第六百九十九步 · 子模块折叠和添加入口的双端对照

GPUI 已在第六百八十七步提供可折叠标题和右侧 `+`。Tauri 分支的子模块侧栏采用同样的操作。空状态和已有条目都能折叠。`+` 在折叠时仍可使用，激活后展开并聚焦 URL。同一仓库折叠时保留草稿，切换仓库时清除旧添加草稿和待确认的停用操作。[Tauri 空状态](linux-submodule-header-parity/tauri-empty-expanded.png) · [Tauri 折叠状态](linux-submodule-header-parity/tauri-empty-collapsed.png) · [Tauri 添加表单](linux-submodule-header-parity/tauri-add-from-collapsed.png) · [GPUI 折叠状态](linux-submodule-disclosure/empty-collapsed.png)

Linux X11 回放验证了 Tauri 鼠标和键盘折叠、从折叠状态激活 `+`、URL 焦点、草稿恢复和取消。两端都用本地夹具实际添加了子模块，索引仅新增 `.gitmodules` 和子模块路径，HEAD 保持原值。添加后的列表均可再次折叠和展开。[Tauri 添加后](linux-submodule-header-parity/tauri-populated-reopened.png) · [双端回放](linux-submodule-header-parity/result.json)

新增的 Web 回归测试使用实际的 Disclosure，覆盖空列表从 `+` 展开、输入焦点、取消和切库清理草稿。

Linux `make check` 通过。

## 第七百步 · Workspace 菜单的弹层和行高

Workspace 菜单复用 Repository 的弹层、打开态标题字色和行高。在 Linux X11 的默认浅色对照中，两端填充区均为 178 × 246 px，顶部填充均从窗口第 40 行开始，底边描边 RGB 一致。六个图标的纵向像素范围一致，菜单项中心间距为 38 px。本轮测得 Workspace 弹层左缘相差 3 px，行内的图标及文字水平位置与删除项颜色继续纳入 U1。[Tauri](linux-workspace-menu-popup/tauri-empty-workspace-menu.png) · [GPUI](linux-workspace-menu-popup/gpui-empty-workspace-menu.png) · [测量与回放](linux-workspace-menu-popup/result.json)

双端回放验证了无 Workspace 时 AI 项禁用，分别选中两个 Workspace 后直接进入各自的 AI 设置，未保存时配置无写入。Repository 回放复核了常态、悬停、打开字色、圆角、描边、上／下留白点击和 Esc 关闭。

GPUI Repository → Fetch 的无仓库禁用、防止重复派发、认证取消与重试、Escape 焦点恢复和点击外部关闭均通过。Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第七百零一步 · Workspace 删除项的文字与图标颜色

删除项的文字和图标使用危险色，禁用时保留红色并降到 50% 不透明度。Linux X11 在系统浅色环境下切换应用浅色和手动深色，GPUI 与 Tauri v0.12.2 的四个状态都取到了相同的目标 RGB。截图上排为 Tauri，下排为 GPUI，左列为启用，右列为禁用。系统跟随深色时 Tauri 另有媒体查询颜色，仍待对照。[浅色](linux-workspace-delete-color/light.png) · [手动深色](linux-workspace-delete-color/dark.png) · [像素取样](linux-workspace-delete-color/result.json)

双端点击禁用项均未打开删除确认。选中临时 Workspace 后，删除项打开确认框，按 Esc 取消后 Workspace ID、名称和设置均未变化。Workspace 菜单的横向位置与行内水平间距仍待对齐。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 129 项 GPUI 测试通过。

## 第七百零二步 · 系统深色下的 Workspace 删除项

Linux X11 在系统深色环境下启动两端。选择跟随系统或手动深色时，删除项的文字和图标均取到 Tauri 的 `#e05a5a`，禁用时取到 `#884547`。强制使用应用浅色时仍取到浅色值。系统浅色下手动深色的 GPUI 也复测了上一轮的 `#db3b3e`。截图上排为 Tauri，下排为 GPUI，左列为启用，右列为禁用。[系统深色](linux-workspace-delete-system-theme/system.png) · [手动深色](linux-workspace-delete-system-theme/dark.png) · [强制浅色](linux-workspace-delete-system-theme/light.png) · [取样与回放](linux-workspace-delete-system-theme/result.json)

三种设置的双端回放均确认禁用项不弹出确认框，启用项打开确认框，Esc 取消后 Workspace ID、名称和设置不变。GPUI 由工作台监听系统外观事件，已打开的 Workspace 菜单需重开才会重取删除项颜色。Windows 原生外观取值仍待实机验证。

在无 GTK 深色设置的独立 D-Bus 会话中，GPUI 启动后收到 XDG Settings 门户的浅色 → 深色 → 浅色通知。工作台即时重绘，每次重新打开 Workspace 菜单时，删除文字像素依次为 `#ff383c`、`#e05a5a`、`#ff383c`。[门户回放](linux-workspace-delete-system-theme/portal-live-switch.png)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百零三步 · Workspace 与 Repository 菜单的行内水平间距

两个 GPUI 菜单的自定义行增加 6 px 水平内边距，图标与文字之间使用 8 px 间隔。Linux X11 默认浅色下，以各自弹层的填充左缘为基准，13 行的图标两侧和文字起点与 Tauri 的差值均在 1 px 以内。整个弹层的左缘仍有差异，本轮实测 Workspace 为 4 px、Repository 为 2 px。[Workspace 原版](linux-app-menu-row-spacing/tauri-workspace.png) · [Workspace 预览](linux-app-menu-row-spacing/gpui-workspace.png) · [Repository 原版](linux-app-menu-row-spacing/tauri-repository.png) · [Repository 预览](linux-app-menu-row-spacing/gpui-repository.png)

删除项在绘制时取色。Linux 的独立 XDG Settings 门户回放保持菜单打开，浅色 → 深色 → 浅色期间图标和文字均随主题更新。禁用时点击无动作，启用后的确认可用 Esc 取消，Workspace 数据不变。双端通过 Workspace AI 入口检查，GPUI 也通过 Repository 的 Auth 取消与重试、忙时禁用、Esc 恢复焦点及点击外部关闭。[打开状态下的主题回放](linux-app-menu-row-spacing/gpui-open-menu-portal.png) · [测量与回放](linux-app-menu-row-spacing/result.json)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百零四步 · 应用菜单标题与弹层的横向位置

窗口内四个应用菜单标题统一使用 12 px 字号、两侧各 10 px 内边距，按钮间隔 2 px。Linux X11 在默认浅色下双端对照，Workspace 弹层的填充左缘在英文均为 x=51、简体中文均为 x=55。Repository 在英文均为 x=135、简体中文均为 x=113。File 弹层的左缘仍相差 4 px，继续纳入 File 弹层样式对齐。截图上排为 Tauri，下排为 GPUI，左列为 Workspace，右列为 Repository。[英文](linux-app-menu-trigger-placement/en.png) · [简体中文](linux-app-menu-trigger-placement/zh-CN.png) · [坐标与回放](linux-app-menu-trigger-placement/result.json)

两个语言的四个菜单均通过点击打开及 Esc 关闭。另在 GPUI 回放了 File 的 About 与 General 快捷键、Workspace 切换后的 AI 设置入口，以及 Repository Fetch 的忙时禁用、认证重试与关闭后焦点恢复。

Branch 回放验证 detached HEAD 禁用五项操作，有分支的仓库可打开 PR 预览。Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百零五步 · File 弹层外观与窗口边界

File 使用应用菜单的弹层、标题打开态和四个自定义行。菜单边界在可见窗口两侧保留 12 px 给外描边。Linux X11 英文与简体中文的双端截图中，File 填充左缘均为 x=13、顶部均为 y=40。英文填充宽度仍相差 2 px，简体中文宽度一致。两种语言的 GPUI 底部比 Tauri 高 3 px，分隔线在 y=167，Tauri 为 y=168，剩余差异继续纳入 U1。截图左侧为 Tauri，右侧为 GPUI。[英文](linux-file-menu-popup/en.png) · [简体中文](linux-file-menu-popup/zh-CN.png) · [像素与回放](linux-file-menu-popup/result.json)

双端截图均可识别 Settings 行右侧的 `Ctrl+,`。点击 Settings、About，以及在菜单关闭后用 `Ctrl+,` 打开 General 均通过。英文和简体中文的 File 菜单均可用 Esc 关闭。Workspace 无选中项的禁用状态、切换后的 AI 入口及未保存时配置无写入通过回归检查。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百零六步 · Branch 弹层与行高

Branch 菜单复用应用菜单的外观、打开态和行布局。Linux X11 在默认浅色下，Tauri 和 GPUI 的英文填充左缘均为 x=218，简体中文均为 x=159。两种语言的填充区均在 y=40 至 y=247，五行图标的纵向像素范围一致。GPUI 的填充宽度在英文多 8 px、简体中文多 1 px，最长一项的文字宽度仍待对齐。截图左侧为 Tauri，右侧为 GPUI。[英文](linux-branch-menu-popup/en.png) · [简体中文](linux-branch-menu-popup/zh-CN.png) · [测量与回放](linux-branch-menu-popup/result.json)

双端回放验证 detached HEAD 下五项操作均禁用，切回有分支的仓库后可打开本地 PR 提示词预览。取消后 HEAD、refs 和 Workspace 设置均保持原值。File 的宽高和分隔线差异继续保留在 U1，使用 Kit 原生分隔项以保持键盘跳过和点击语义。[File 差异](review.md#第七百零五步--file-弹层外观与窗口边界)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百零七步 · 应用菜单悬停切换

窗口内的四个菜单共享打开状态。Linux X11 双端在 File 打开后依次悬停 Workspace、Repository、Branch 和 File，回放中每次只显示一个弹层。移出标题区时当前弹层仍打开。按 Esc 或点击外部关闭后，单纯悬停标题不会再次打开弹层。截图由上到下为 File、Workspace、Repository、Branch。[Tauri](linux-app-menu-hover-switch/tauri-hover-sequence.png) · [GPUI](linux-app-menu-hover-switch/gpui-hover-sequence.png) · [回放结果](linux-app-menu-hover-switch/result.json)

GPUI 回放额外确认，切换到 Workspace 后按 Esc 将焦点交还 Workspace 标题，Enter 能重开。切换到 File 后连续发送 Esc 与 Enter，再用方向键与 Enter，仍可打开 Settings。Repository 的 Fetch 忙时禁用、认证取消后重试和外部点击关闭也通过回归检查。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百零八步 · Linux 应用菜单的拉丁文字宽度

默认字体下，Linux 应用菜单为 ASCII 标签选用已安装的 Arial 或 Liberation Sans，以贴近 WebView 的字宽。非 ASCII 标签沿用原字体。显式字体优先，回放用 DejaVu Sans 对照确认两组菜单的宽度和左缘在修改前后相同。WebKit 字宽探针、两端截图及 GPUI 诊断确认，默认英文标签的宽度差异主要来自字体。[英文](linux-app-menu-latin-metrics/applied-en.png) · [简体中文](linux-app-menu-latin-metrics/applied-zh-CN.png) · [自定义 DejaVu Sans](linux-app-menu-latin-metrics/custom-final-en.png) · [测量与回放](linux-app-menu-latin-metrics/result.json)

双端默认英文 File 的填充宽度均为 178 px。Branch 从 GPUI 261 px 缩至 251 px，本轮 Tauri 为 253 px。简体中文 File 均为 178 px，Branch 相差 1 px。英文和简体中文均通过 File、Branch 打开与 Esc 关闭，GPUI 复测了四菜单悬停切换、快捷重开和方向键打开 Settings。File 分隔线和底部高度继续纳入 U1。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百零九步 · File 弹层底边与退出项外留白

File 的弹层底部增加 3 px 留白，填充区与 Tauri 一样从 y=40 到 y=220。留白由弹层接收，Exit 保持原有的菜单项和命中区域。Linux X11 双端点击分隔线周围的 y=167、168、169 和底部的 y=211、217、219 时，菜单均保持打开。截图左侧为打开后，右侧为点过 y=219 后。[Tauri](linux-file-menu-clearance/tauri.png) · [GPUI](linux-file-menu-clearance/gpui.png) · [测量与回放](linux-file-menu-clearance/result.json)

按 Esc 关闭及点击 Settings 均通过。GPUI 的四菜单悬停切换、快捷重开和键盘派发也通过回归检查。Kit 分隔线仍在 y=167，Tauri 在 y=168，线条长度和 Exit 文字位置仍有差异。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十步 · 禁用菜单项的文字与图标颜色

普通禁用项的文字和图标以主文字色和 50% 不透明度绘制。Linux X11 双端在 Workspace 的禁用 Rename 上取样，默认浅色均为 RGB (136, 136, 137)，Tide 为 (133, 137, 142)，默认深色为 (144, 144, 147)。鼠标移到禁用项时取样区域保持相同。截图左侧为 Tauri，右侧为 GPUI，下排为悬停状态。[默认浅色](linux-app-menu-disabled-ink/native-blue.png) · [Tide](linux-app-menu-disabled-ink/tide.png) · [默认深色](linux-app-menu-disabled-ink/dark-native-blue.png) · [测量与回放](linux-app-menu-disabled-ink/result.json)

File Settings 悬停底色在 Tide 和默认深色一致，默认浅色的蓝色通道相差两个等级。鼠标打开 File 后移出菜单并按 Down，GPUI 会给 Settings 填充高亮，Tauri 本次回放的该行保持弹层底色。默认浅色下，两端均在 Esc 后用 Enter 重开，随后按 Down 时也观察到高亮差异。该图上排为 Enter 重开后，下排为按 Down 后。悬停底色和键盘高亮仍待对齐。[键盘回放](linux-app-menu-disabled-ink/native-blue-keyboard-reopen.png)

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十一步 · 菜单项的鼠标悬停底色

Kit 的共享悬停色取自次级表面，对应 Tauri 菜单项和列表项使用的 `bg-default`。这次实测 File Settings 的悬停底色在两端均为默认浅色 RGB (223, 223, 223)、Tide (230, 235, 239)、默认深色 (32, 32, 34)。截图左侧为 Tauri，右侧为 GPUI，三行分别是默认浅色、Tide、默认深色。该主题值也供 Kit 的工具选择按钮和列表控件使用。[截图](linux-app-menu-hover-fill/comparison.png) · [测量与回放](linux-app-menu-hover-fill/result.json)

GPUI 的四菜单悬停切换、快速重开、方向键与 Enter 派发 Settings、关闭后焦点恢复均通过回归。用键盘选中时，GPUI 仍绘制 Kit 的整行底色，Tauri 在对照路径下保持弹层底色，仍列为 U1 差异。

Linux `make check`、GPUI 构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十二步 · File 菜单的键盘焦点与派发

Linux X11 默认浅色英文下，鼠标打开 File 并移到菜单外，按 Down 后 Tauri 的弹层像素保持不变，随后 Enter 回到工作台。GPUI 给 Settings 填充底色，Enter 打开 Settings。鼠标停在 Settings 上再按 Down 时，Tauri 的底色仍留在 Settings，GPUI 将底色移到 About。此时两端按 Enter 都打开 About。Tauri 的两次独立回放均复现这两条路径。截图左列为 Tauri，右列为 GPUI，上排鼠标在菜单外，下排鼠标停在 Settings，均取按 Down 后的状态。[对照截图](linux-app-menu-keyboard-routing/comparison.png) · [逐键记录](linux-app-menu-keyboard-routing/result.json)

五组场景中，Tab 后弹层在两端都保持打开。直接按 Enter 后，Tauri 仍显示 File，GPUI 回到工作台。经 Escape → Enter 重开，再按 Down → Enter，本轮两次 Tauri 回放打开 About，GPUI 打开 Settings。先前的连续回放中 Tauri 的重开和触发结果曾变化，后续需继续检查焦点目标与打开方式。Kit 的 PopupMenu 共用当前项来绘制高亮和派发动作，本次只记录差异，交接表 U1 仍待对齐。

Linux `make check` 通过。

## 第七百一十三步 · 应用菜单的悬停与键盘目标

标题栏的四个应用菜单继续使用 GPUI Kit 的 Popover，菜单行独立跟踪鼠标悬停和键盘目标。鼠标打开 File 后移出菜单，按 Down 时底色不变，随后 Enter 关闭菜单并回到工作台。鼠标停在 Settings 时，Down 将键盘目标移到 About，底色留在 Settings，Enter 打开 About。Escape → Enter 重开后，再按 Down → Enter 也打开 About。这三条路径与 Linux 上的 Tauri v0.12.2 对照一致。键盘目标作为活动项提供给辅助技术。[前后对照](linux-app-menu-keyboard-alignment/comparison.png) · [测量与回放](linux-app-menu-keyboard-alignment/result.json)

GPUI 通过四菜单悬停切换、Escape 后回到标题、快速重开、外部点击关闭，以及 Repository Fetch 无仓库时禁用、忙时跳过、认证取消和键盘重试回归。File 的鼠标打开 → Tab → Enter 路径仍有差异，Tauri 保持菜单打开，GPUI 关闭。悬停填充的水平范围在中心行仍是 Tauri x=23–180、GPUI x=17–186，继续纳入 U1。

Linux `make check`、GPUI 调试构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十四步 · 应用菜单的悬停宽度与侧边留白

应用菜单行两侧各增加 6 px 留白，同时减少行内边距。Linux X11 默认浅色英文下，File 的 Settings 悬停区从 x=17–186 收到 x=23–180，与 Tauri v0.12.2 一致。Workspace 的 New 也在双端取到相同的 x=61–218。GPUI 四个菜单在无悬停状态下的截图裁区与修改前逐像素一致，涵盖文字、图标和快捷键提示。[对照截图](linux-app-menu-hover-inset/comparison.png) · [坐标与回放](linux-app-menu-hover-inset/result.json)

在 File 左右留白各点一次，两端均保持菜单打开。点击悬停区内靠近左右边缘的位置均打开 Settings。GPUI 四菜单切换、快速重开、焦点恢复和 Repository Fetch 忙时禁用、认证重试均通过。File 的 Tab → Enter 路径仍属 U1 差异。

Linux `make check`、GPUI 调试构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十五步 · 应用菜单的 Tab 焦点

Tab 和 Shift+Tab 由应用菜单处理，焦点留在弹层。Linux X11 默认浅色英文下，鼠标打开 File 后，按 Tab 再按 Enter 或 Space，双端均保持菜单打开。Tab 后按 Escape 关闭，随后 Enter 可从标题重开。GPUI 在 Shift+Tab 后直接按 Enter 会关闭菜单，Tauri 三轮回放中两次关闭、一次保持打开，继续保留这个差异。截图左列为 Tauri，中列为修改前的 GPUI，右列为修改后的 GPUI。[状态截图](linux-app-menu-tab-focus/comparison.png) · [逐键记录](linux-app-menu-tab-focus/result.json)

Tab 后按 Down 再按 Enter，双端均打开 Settings。先悬停 Settings 或用键盘重开 File 后，Tab 保留当前命令，Enter 打开 Settings。对话框结果在转场稳定后取样。GPUI 通过四菜单悬停切换、快速重开、外部点击关闭，以及 Repository Fetch 忙时禁用和认证重试回归。File 分隔线和 Exit 行位置继续纳入 U1。

Linux `make check`、GPUI 调试构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十六步 · File 分隔线和 Exit 行

File 分隔线改为 1 px 高，使用与 Tauri 一致的细边框色及两侧留白。Linux X11 英文下，默认浅色、默认深色和 Tide 浅色均在两端测得 x=28–175、y=168，弹层填充区仍为 y=40–220。默认浅色下，Exit 悬停区均为 y=175–210，图标与文字的像素边界也相同。[截图](linux-file-menu-divider/comparison.png) · [坐标与回放](linux-file-menu-divider/result.json)

默认浅色双端回放确认点击分隔线前后和底部留白均保持菜单打开。Tab 后连续按三次 Up 再按 Enter，方向键跳过分隔线并打开 About。Escape 关闭、鼠标点击 Settings、GPUI 四菜单悬停切换和快速重开也通过。后续继续核对 Branch 英文弹层宽度及 Shift+Tab 的基准差异。

Linux `make check`、GPUI 调试构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十七步 · Branch 英文弹层宽度

Linux 默认拉丁字体的应用菜单行使用 14.2 px 补偿 WebKit 和 GPUI 的文字宽度差。默认英文的 Branch 弹层从 251 px 调整到 253 px，和 Tauri v0.12.2 一致。最长一行的文字像素宽度由 192 px 增至 194 px，Tauri 为 195 px。这轮两端弹层左缘分别为 Tauri x=217、GPUI x=218。[截图](linux-branch-menu-english-width/comparison.png) · [坐标与回放](linux-branch-menu-english-width/result.json)

默认简体中文的 Branch 宽度仍为 Tauri 208 px、GPUI 209 px，GPUI 只有 ASCII 的 PR 字样像素发生变化。显式使用 DejaVu Sans 时，GPUI 的 File 和 Branch 截图裁区逐像素一致，双端 Branch 仍为 273 px。默认英文 File 保持 178 px，分隔线和 Exit 行的坐标、点击和方向键回放均通过。四个应用菜单的悬停切换、关闭、快速重开和 Settings 派发也通过。

Linux `make check`、GPUI 调试构建、格式检查、Clippy 和 130 项 GPUI 测试通过。

## 第七百一十八步 · 进入发行验收

项目负责人决定跳过 U1、U2、U3，接受已记录的界面细节差异。后续按 P1 → P2 → P3 → P4 → V1 → C1 推进，macOS 和 Windows 的功能、迁移、升级回退和发行实机验证留到最后。

P1 以 `3399a996` 为候选代码。已核对 GitHub Actions 的运行编号与完整提交一致。预览工作流包含 Ubuntu、macOS 和 Windows 的构建与测试，Ubuntu 还会上传 DEB 和 AppImage，并对 AppImage 运行 X11 启动检查。候选运行尚未结束，产物和最终结论留待回写。[候选运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289)

交接和计划已更新。Linux `make check` 通过。

## 第七百一十九步 · P1 Windows 候选构建与产物校验准备

候选代码 `3399a996` 的 Windows 任务已通过格式检查、Clippy、原生测试、Clone 边界测试及锁定依赖的构建。预览工作流的 Windows 任务构建可执行文件，NSIS 安装包属于 P4。[Windows 候选任务](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289/job/142924654364)

已用历史运行 `46608445247` 的 DEB 和 AppImage 验证下载与校验流程。两个 ZIP 的 SHA-256 均与 GitHub 元数据一致，解包后的 AMD64 可执行文件逐字节一致，桌面启动项和许可检查通过。历史 AppImage 在隔离 X11 中启动，预览 SQLite 档案通过 `quick_check`。候选运行的 DEB、AppImage 和 macOS 结论仍待核对。[历史产物](https://github.com/Yangshifu1024/GitWave/actions/runs/46608445247) · [候选运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289)

Linux `make check` 通过。

## 第七百二十步 · P1 本地候选 release 包复验

在 Debian 13 amd64 用 `3399a996` 的构建输入执行锁定依赖的 release 构建，使用同一个二进制生成 `0.12.2~gpui1` 的 DEB 和 AppImage。核对了 appimagetool 与 AppImage 公钥的固定 SHA-256，并用该公钥验证上游 Type 2 runtime 签名。解包后二进制逐字节相同，两个桌面启动项和许可文件均通过核查。

| 本地文件 | SHA-256 |
| --- | --- |
| `gitwave-gpui-preview_0.12.2~gpui1_amd64.deb` | `92b7e51a1be4556a4f0cba1f08ed3fbd1cd7ad8a83b8e14f61e07fa7b378738b` |
| `GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage` | `56d255329c7448cd7dda91768174db0fe66a16cf39411d6ffa41a4d2af78c4b7` |
| 两个包内的 `gitwave-gpui` | `242ff16cc235ceb5ce64d3446c9ba32c7e36195f8e38c3dc068b8f3ed1152c14` |

DEB 按包内桌面启动项的参数运行，AppImage 以解包模式运行。两个隔离 X11 测试均显示预览窗口，SQLite `quick_check` 通过，未创建稳定版档案。DEB 构建出现宿主 glibc 路径重定向警告，依赖字段声明 `libc6 (>= 2.39)`。本地证据覆盖解包启动，Ubuntu CI 产物仍需单独验证。[候选运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289)

Linux `make check` 通过。

## 第七百二十一步 · P1 验收 Ubuntu CI 产物

GitHub Actions 运行 `46726120289` 的候选提交为 `3399a996`。Ubuntu 任务通过格式检查、Clippy、测试、Clone 边界测试、release 构建、DEB 和 AppImage 打包，以及 CI 的 AppImage 冒烟。两份归档通过 GitHub 连接器下载，计算出的归档 SHA-256 与 GitHub 元数据一致。[Ubuntu 任务](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289/job/142924653840)

| CI 文件 | SHA-256 |
| --- | --- |
| DEB ZIP，产物 ID `15531676759` | `856bef7cdc52625c3bfc081f3199b4d5c8a219b089e58974810d361cd9a85661` |
| AppImage ZIP，产物 ID `15532506554` | `69588e35d44e903f4555d34cd252013afb1659aa3b06d3c8c01d8879046f38f4` |
| `gitwave-gpui-preview_0.12.2~gpui1_amd64.deb` | `62fe3068baae025900c9d638dda7f48cc628771527f05f2ae90125922bf925cd` |
| `GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage` | `d70cd5326162b5159ecee251e50fc6899ac6154bf864f17ff7b42ab27e85931e` |
| 两个包内的 `gitwave-gpui` | `83965d63971ae010935cb17893f157c694ce62f14c897281dc7221df75f25296` |

解包后二进制逐字节一致，桌面启动项和许可文件检查通过。DEB 声明 `libc6 (>= 2.39)`。在 Debian 13 的独立 X11 配置中，用 DEB 桌面入口的参数启动解包后的程序，并以解包模式运行 AppImage。两端均打开预览窗口，SQLite `quick_check` 通过，未创建稳定版档案。Windows 候选 CI 已通过，macOS 仍在等待 runner，P1 尚待最后一个任务的结论。[候选运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289)

Linux `make check` 通过。

## 第七百二十二步 · 两份 Ubuntu CI DEB 的升级回退

在 Debian 13 amd64 的隔离 dpkg 根目录中，用较早运行 `46608445247` 的 DEB 安装并打开 Atlas，再用候选运行 `46726120289` 的 DEB 解包、配置和打开。两份包都来自 Ubuntu CI 的 release 构建，已核对原始包和安装后二进制的 SHA-256。两份 CI 快照的原始版本号相同，回放仅调整归档所有权，并将候选包的测试版本号改为 `0.12.2~gpui2`。使用宿主依赖记录，保留 dpkg 依赖检查。[回放结果](linux-ci-deb-upgrade/result.json)

候选版切到 Beacon 后回退，较早版仍打开 Beacon，安装后的二进制也恢复为较早版。卸载后预览 SQLite `quick_check` 通过，仓库和工作区记录、稳定版档案及宿主 dpkg 记录保持原值。本轮覆盖隔离升级回退，系统级签名包仍待验收。[选库截图](linux-ci-deb-upgrade/selection.png)

Linux `make check` 通过。

## 第七百二十三步 · P1 切换 macOS 预览 runner

项目负责人同意将 GPUI preview 矩阵中的 macOS runner 从 `macos-15` 改为 `macos-latest`。推送前，旧运行的 Ubuntu 和 Windows 已通过，macOS 仍在排队。新矩阵为 `ubuntu-24.04`、`macos-latest`、`windows-latest`。已核对 YAML、runner 矩阵和工作流变更的 push 触发路径。[旧候选运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289)

Linux `make check` 通过。

## 第七百二十四步 · P1 新矩阵的 Windows 构建

候选提交 `e3b15261` 的预览运行已使用 `macos-latest`。Windows 的格式检查、Clippy、原生测试、Clone 边界测试和锁定依赖的构建均通过。Ubuntu 尚未上传产物，macOS 仍在等待 runner。旧运行中的 macOS 15 任务在取得 runner 前被取消。[新运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166) · [Windows 任务](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166/job/142948808332)

Linux `make check` 通过。

## 第七百二十五步 · P1 通过 macos-latest 构建

候选提交 `e3b15261` 的 macOS 任务已通过格式检查、Clippy、原生测试、Clone 边界测试和锁定依赖的构建。该预览工作流的 macOS 任务提供构建与测试结论，P3 再验收安装包、签名、公证和实机启动。Windows 同轮已经通过，Ubuntu 尚在安装构建依赖。[macOS 任务](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166/job/142948807543) · [候选运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166)

Linux `make check` 通过。

## 第七百二十六步 · P1 三平台候选和 Ubuntu 产物通过

候选 `e3b15261` 的 Ubuntu、`macos-latest` 和 Windows 均通过预览构建与测试。Ubuntu 通过 release 构建、DEB 和 AppImage 打包及 AppImage 冒烟。两个归档的 SHA-256 与 GitHub 元数据一致。DEB 版本为 `0.12.2~gpui1`，架构为 `amd64`。两个包内的 ELF 二进制逐字节一致，桌面启动项和许可文件通过校验。[候选运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166) · [Ubuntu 任务](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166/job/142948808300)

| 校验对象 | SHA-256 |
| --- | --- |
| DEB 归档 `15535093506` | `b967cc66356c2dcfa8691dab71dc48747101577ee2f0e3e50f35fa6550d694cb` |
| AppImage 归档 `15536805861` | `bd88b96d38c491b53155f5fed3d3a4050c7c450f9031986adbc481322ba9dee6` |
| 两个包内的 `gitwave-gpui` | `83965d63971ae010935cb17893f157c694ce62f14c897281dc7221df75f25296` |

在两个独立的 Xvfb 会话中，分别用 DEB 桌面入口的参数启动解包程序，以及以解包模式启动 AppImage。两者均打开预览窗口，隔离的 SQLite 档案通过 `quick_check`。P1 完成，进入 P2。

Linux `make check` 通过。

## 第七百二十七步 · P2 建立 Linux arm64 原生验收

新增独立的 GPUI Linux arm64 preview 工作流，在 `ubuntu-24.04-arm` 使用锁定依赖构建 release，复用现有脚本打包 arm64 DEB 和 AppImage。分别在隔离 X11 中启动并检查 SQLite 档案，成功后上传两个包。工作流固定 arm64 appimagetool 的 SHA-256，并验证上游 Type 2 runtime 的签名。[arm64 工作流](../../../.github/workflows/gpui-linux-arm64.yml)

本地校验了 YAML、Shell 语法和 arm64 appimagetool 的 ELF 架构及 SHA-256。原生构建、打包和启动结论待 GitHub Actions 返回。GitWave 发行签名与自更新验收仍在 P2。

Linux `make check` 通过。

## 第七百二十八步 · P2 接入 Linux AppImage 签名安装

GPUI 只为当前架构的 `gpui-linux-*` 发行条目提供 AppImage 安装。下载目标是对应 GitHub Release 上的 GPUI AppImage。安装前使用 GitWave 发行公钥验证 Minisign 签名，再核对签名中的文件名、版本以及 Type 2 ELF 架构。通过后在原目录用临时文件原子替换，保留执行权限。安装结果跨更新弹窗保留，可从弹窗重启，重启沿用原启动参数。Linux 的 DEB/RPM 路径显示更新提示并打开发行页。

使用临时密钥签出的测试夹具验证签名、文件名和版本，并覆盖篡改负例。用 P1 的实际 AppImage 核对了解包运行时提供的 `APPIMAGE`、`APPDIR` 和程序路径。当前公开的稳定版发行清单只提供 Tauri 产物，GPUI 签名条目的生成与整包更新、失败保留旧包、重启回放仍待后续验收。

Linux `make check`、GPUI Clippy 和 132 项原生测试通过。

## 第七百二十九步 · P2 整包签名校验与替换回放

用 `3399a996` 和 `e3b15261` 的两个 CI AppImage 做隔离回放。用临时密钥对 `e3b15261` 整包签名，签名版本 `0.12.3` 仅用于回放，包内二进制为原候选。给签名包追加字节后，生产代码的替换函数拒绝更新，安装路径里的旧包字节保持原样。用原始签名包重试后，安装路径换成新版包，权限保持 `0751`。重新运行该路径，在隔离 X11 中打开窗口，SQLite `quick_check` 通过。[旧候选 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46726120289) · [新候选 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166)

在 Rust 测试中固化了拒绝后保留旧包、成功后保留权限的检查。这个回放覆盖签名验证、整包替换和重新打开，正式发行签名、应用内 HTTPS 下载与重启按钮仍待验收。

Linux `make check`、GPUI Clippy 和 132 项原生测试通过。

## 第七百三十步 · P2 回放 AppImage HTTPS 下载

在本地 HTTPS 服务上用上一步的真实 CI AppImage 和临时签名，执行 GPUI 下载及替换逻辑。未信任的 TLS 证书、HTTP 404 和包内容篡改均被拒绝，三次失败后安装路径里的旧包字节保持原样。使用测试 CA、正确的签名和完整包后，整包经 HTTPS 下载并成功替换。重新打开已替换的 AppImage，隔离 X11 启动和 SQLite `quick_check` 均通过。

回放直接调用 GPUI 下载逻辑，测试客户端仅信任本地 CA。正式 GitHub 更新端点、发行私钥对应的签名产物和界面重启按钮仍待验收。

Linux `make check`、GPUI Clippy 和 132 项原生测试通过。

## 第七百三十一步 · P2 Linux arm64 原生候选通过

`951892cd` 的 `ubuntu-24.04-arm` 任务通过锁定依赖的 release 构建，生成 `gitwave-gpui-preview_0.12.2~gpui1_arm64.deb` 和 `GitWave-GPUI-Preview-0.12.2-gpui1-aarch64.AppImage`。两个包分别在隔离 X11 中打开预览窗口并通过 SQLite `quick_check`。AppImage 的构建步骤也验证了上游 Type 2 runtime 的签名。[arm64 任务](https://github.com/Yangshifu1024/GitWave/actions/runs/46771046777/job/143084320601)

归档 `15552766829` 为 56,061,358 字节。上传日志与 GitHub API 显示相同的 SHA-256 `b741b01e9d3c6177e8f7c440ab1710cfff30c9d9ff9c5b4bec99a1885a5313f2`。ZIP 超出工作区 32 MiB 单文件传输上限，本地未解包。该轮验收覆盖 `951892cd` 的原生构建和分发，签名自更新是后续候选中的改动。[归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46771046777/artifacts/15552766829)

## 第七百三十二步 · P2 回放 AppImage 更新重启与 DEB 更新提示

从 `ed169017` 的隔离源码副本打出 `0.12.2` 和 `0.12.3` 测试包，副本的发行端点指向本地 HTTPS 服务，并使用临时签名密钥和 CA。在 X11 启动 `0.12.2` AppImage，更新弹窗显示新版本。点击 Download & Install 后，原路径上的包 SHA-256 变为新版的 `2e838538faa5ec77532e2404d07e204d1ae7225073851f845af04e2693c6bac8`。点击 Restart Now，旧进程退出，新进程启动并沿用 `--preview-profile`，SQLite `quick_check` 通过。[AppImage 重启界面](linux-gpui-updater/appimage-restart.png)

从 `0.12.2` DEB 解包启动，更新弹窗显示 DEB/RPM 手动下载说明。点击 Open Releases Page 后，测试打开器收到了本地发行页地址，隔离档案完整性检查通过。RPM 共用此界面路径，RPM 安装包尚待回放。两次回放均使用测试发行端点，正式 GPUI 签名产物仍待验证。[DEB 更新界面](linux-gpui-updater/deb-manual-update.png)

Linux `make check` 通过。

## 第七百三十三步 · P2 RPM 更新提示与发行页入口通过

使用 `rpmbuild` 将同一个 `ed169017` 的 `0.12.2` 测试二进制打成 `gitwave-gpui-preview-0.12.2-1.x86_64.rpm`。从 RPM 解包后在独立 X11 档案启动，识别到本地 HTTPS 端点的 `0.12.3` 发行条目，弹窗显示 DEB/RPM 手动下载说明。点击 Open Releases Page，测试打开器收到预期的本地发行页地址，SQLite `quick_check` 通过。这次使用解包启动验证应用行为，未执行系统级 RPM 安装。[RPM 更新界面](linux-gpui-updater/rpm-manual-update.png)

包含 AppImage 更新代码的候选 `ed169017` 已通过 Ubuntu、macOS 和 Windows 的同轮 GPUI preview 构建与测试。P2 还待正式 GPUI 发行签名验收。[候选 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46772954327)

Linux `make check` 通过。

## 第七百三十四步 · P2 建立正式 AppImage 签名候选验收

用独立工作流核对已通过的 `ed169017` 三平台运行，并把其中的 AMD64 AppImage SHA-256 固定为 `4a78b8fa90a460c32e4e6753de72001be29fb2f5c3e8af97e2918a17bbb76869`。签名步骤使用仓库现有的发行密钥。另一个步骤使用 GitWave 公钥验证签名，并检查签名绑定的文件名和版本，生成 `gpui-linux-x86_64` 清单条目。签名和清单随候选包作为 Actions 产物上传。[输入候选](https://github.com/Yangshifu1024/GitWave/actions/runs/46772954327) · [签名工作流](../../../.github/workflows/gpui-linux-signing.yml)

在本地下载并核对了输入 ZIP 摘要。用临时密钥对实际候选包签名后，清单生成通过。签名版本错误和使用不匹配的正式公钥验证时均被拒绝。同一公钥可验证已发布的 Tauri `0.12.2` AppImage 签名和签名中的文件名、版本。正式 GPUI 签名候选待 GitHub Actions 验证。[稳定版产物](https://github.com/Yangshifu1024/GitWave/releases/tag/v0.12.2)

Linux `make check`、工作流 YAML 和 Shell 语法检查通过。

## 第七百三十五步 · P2 正式 AppImage 发行签名通过

签名运行 `46774796557` 使用仓库发行密钥签出了 `ed169017` 的 AMD64 AppImage。下载归档 `15554625421` 后验证 SHA-256 `ab0d115a6826133c4264adae9a4d976bd8abf2cde9f53338e4bda658cfcbecb3` 与 GitHub 元数据一致。包 SHA-256 保持 `4a78b8fa90a460c32e4e6753de72001be29fb2f5c3e8af97e2918a17bbb76869`。本地使用 GitWave 发行公钥验签成功，签名绑定 `GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage` 和版本 `0.12.2`。[签名 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46774796557) · [签名归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46774796557/artifacts/15554625421)

本地生成的清单与 CI 归档逐字节一致。签名候选在隔离 X11 中启动，SQLite `quick_check` 通过。P2 完成，进入 P3。正式签名的复验范围为 AMD64 候选，arm64 的构建与启动证据见第七百三十一步。稳定版更新源留在切换阶段接入。

Linux `make check` 通过。

## 第七百三十六步 · P3 建立 macOS App 和 DMG 候选构建

Apple Silicon 预览包使用 `cargo-packager 0.11.8` 创建 `.app` 和 `.dmg`。预览包保留独立的 bundle ID 和档案，Finder 启动时使用独立档案。候选工作流使用现有 Apple 凭据签名，将 `.app` 与 `.dmg` 公证并装订，核对签名、Gatekeeper、架构、版本、许可和磁盘映像挂载内容后上传 Actions 产物。[打包说明](../../native-build.md) · [macOS 工作流](../../../.github/workflows/gpui-macos-package.yml)

本地验证工作流和 Shell 语法，以及生成配置符合 `cargo-packager 0.11.8` 的配置 schema。复用的许可文件步骤生成的 Linux DEB 文档目录与旧 CI 包一致。macOS 原生打包、签名和公证结论以 CI 为准，更新与实机行为仍待验收。

Linux `make check`、GPUI Clippy 和 132 项原生测试通过。

## 第七百三十七步 · P3 接入 macOS 签名更新与重启

macOS 发布候选增加签名 `.app.tar.gz` 和 `gpui-darwin-aarch64` 清单条目。安装前复用 Linux 的 HTTPS 下载与 GitWave 发行验签，再核对 bundle 标识、版本和已安装应用的 designated requirement。通过后用同卷的 `RENAME_SWAP` 原子替换 `.app`，从更新弹窗重启到应用包路径。原生 CI 会测试交换失败保留旧路径、成功交换两个 bundle，并检查更新归档解包后的代码签名和装订票据。

本地复验正式 Linux AppImage 后生成的清单与 P2 归档一致。用临时密钥签出的 macOS 归档夹具生成了预期条目。首轮 macOS 打包正在构建，原生更新、签名产物与实机重启证据仍待验证。[首轮 macOS CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46775912322)

Linux `make check`、GPUI Clippy 和 132 项原生测试通过。

## 第七百三十八步 · P3 首轮 macOS 签名安装包通过

`36e008c1` 的 `macos-latest` 原生构建通过。CI 使用 Apple Developer ID 签名，公证 `.app` 和 `.dmg` 并装订票据。应用和磁盘映像均通过 Gatekeeper 检查。DMG 只读挂载后，内含应用通过代码签名和装订检查，二进制与 `.app` 归档源一致。[安装包 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46775912322)

已下载两份 Actions 归档，ZIP SHA-256 与 GitHub 元数据一致。解包确认版本 `0.12.2`、bundle ID `desktop.gitwave.work.gpui-preview`、Mach-O arm64 架构和许可文件。DMG 公证 JSON 状态为 `Accepted`，请求号 `9d0d75f2-672c-40a4-acc1-22f4113a143a`。

| 产物 | SHA-256 |
| --- | --- |
| `.app.zip` | `e515ed7cfab4475b0033c1f989f76978af711f01c421b1961605026a4f637b84` |
| `.dmg` | `2e9ad521effb232d832babbd5a02dedce9bdefa0631add3ddc8545673f5a9b3c` |

此轮验收覆盖首个 macOS 安装候选。`d97ad15a` 的签名更新归档和原生替换测试仍待 CI。实机安装、更新和重启留给项目负责人。[App 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46775912322/artifacts/15553834336) · [DMG 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46775912322/artifacts/15555526414) · [含更新的 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657827)

Linux `make check` 通过。

## 第七百三十九步 · P3 macOS 原生替换测试通过

`d97ad15a` 在 `macos-latest` 的预览任务通过 Clippy、编译和 132 项原生测试。日志确认执行了 macOS 的两个更新测试，覆盖选择 GPUI 更新条目，以及原生同卷原子交换失败时保留旧包、成功时交换两个目录。Ubuntu 和 Windows 同轮预览任务也通过。生成签名 `.app.tar.gz` 的独立打包任务仍在排队。[macOS 测试日志](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657687/job/143103955592) · [更新归档 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657827)

Linux `make check` 通过。

## 第七百四十步 · P3 macOS 签名更新归档通过

`d97ad15a` 在 `macos-latest` 通过 Apple Silicon release 构建和打包配置下的原生更新测试。`.app` 与 `.dmg` 完成 Apple 签名、公证、票据装订、Gatekeeper 和挂载校验。DMG 公证状态为 `Accepted`，请求号 `d0c533cc-e902-4677-8f3b-d31bec0ce2aa`。用 GitWave 发行密钥签名 `.app.tar.gz` 后，CI 复验归档，还原 `.app` 并验证代码签名和公证票据。[候选 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657827)

已下载三个 Actions 归档，ZIP SHA-256 与 GitHub 元数据一致。本地用 GitWave 发行公钥复验更新包，签名绑定文件名与版本 `0.12.2`。重新生成的 `gpui-darwin-aarch64` 清单与归档逐字节一致。`.app.zip` 和更新归档中的 Mach-O arm64 二进制与 Info.plist 逐字节一致，许可文件一致。[App 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657827/artifacts/15556503645) · [DMG 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657827/artifacts/15556568595) · [更新归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657827/artifacts/15556483657)

| 产物 | SHA-256 |
| --- | --- |
| `.app.zip` | `eb94da0022adc223c6d2a8b29f207ae5802fd9220e4972182b0929c2ccd0a50c` |
| `.dmg` | `6892a89d9db652f87eca51828c3f5890b0cc5280d4f396c77c6e9f82170bcd63` |
| `.app.tar.gz` | `e4b0e789605ab9039320ca61aa1792000978369e0c1a1b032ba2622f5fa9dcde` |

P3 候选验收通过，进入 P4。macOS 的实机安装、更新重启和兼容核对由项目负责人最后执行。

Linux `make check` 通过。

## 第七百四十一步 · P4 建立 Windows x64 NSIS 候选

使用 `cargo-packager 0.11.8` 生成 Windows x64 每用户 NSIS 安装器。预览包使用独立产品名、开始菜单入口、注册表项和数据目录。CI 将回放静默安装、开始菜单入口、预览数据库初始化和卸载，检查卸载后保留数据，并用 GitWave 发行密钥签名通过回放的安装器。签名和 `gpui-windows-x86_64` 清单作为 Actions 产物上传。[打包说明](../../native-build.md) · [工作流](../../../.github/workflows/gpui-windows-package.yml)

复验了已发布的 Tauri `0.12.2` NSIS 安装器。发行独立签名有效，绑定文件名与版本，PE 证书表为空。GPUI 候选沿用这一签名方式。本地 PowerShell 和工作流语法、NSIS 配置 schema 及签名清单夹具通过。Windows 原生打包、安装、签名，以及升级回退待后续验收。[稳定版基准](https://github.com/Yangshifu1024/GitWave/releases/tag/v0.12.2)

Linux `make check`、GPUI Clippy 和 132 项原生测试通过。

## 第七百四十二步 · P4 接入 NSIS 升级和回退回放

Windows 打包任务先验证候选安装与卸载，再从同一源码构建一个仅版本号递增的独立测试安装器。回放按 `0.12.2 → 0.12.3 → 0.12.2` 静默安装，逐次核对注册表版本、不同的实际二进制 SHA-256、同一工作区和 SQLite 完整性。卸载后仍检查预览档案。测试用版本恢复到构建前的原始文件，仅正式候选进入发行签名任务。[升级回放脚本](../../../src-gpui/packaging/replay-windows-upgrade.ps1)

本地使用替代的安装进程和注册表夹具执行了 PowerShell 回放。真实 SQLite 数据通过三个阶段，版本配置恢复后逐字节一致。Windows 原生 NSIS 执行及升级回退仍待 CI。[首轮 NSIS CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46782098699)

Linux `make check` 通过。

## 第七百四十三步 · P4 接入 Windows 签名更新与重启

Windows x64 预览安装版识别 `gpui-windows-x86_64` 清单条目。用户确认下载后，先在临时目录验证 GitWave 发行签名、签名绑定的名称和版本，以及 NSIS 的 PE 文件头。点击 Restart Now 后等待旧进程退出，再使用 NSIS `/S /R` 安装并重新打开默认预览档案。安装失败时尝试重新打开安装路径中的应用，并清理临时安装器。显式传入数据库副本的启动沿用发行页入口。

在 Linux 夹具中检查了 Windows 更新清单选择、PE 文件头检查和 PowerShell 的等待、参数、失败回退及清理。Windows 原生构建、NSIS 安装和实机重启仍待验证。

Linux `make check`、GPUI Clippy 和 132 项原生测试通过。

## 第七百四十四步 · P4 修复 Windows 更新的 Clippy 问题

`403b1d2b` 的 Windows 预览任务在 Clippy 报出 `TempDir::keep()` 的返回值未处理。显式接收保留的目录路径，供已启动的安装进程继续使用临时安装器。等待新提交的 Windows 原生 Clippy 与更新测试结果。[失败日志](https://github.com/Yangshifu1024/GitWave/actions/runs/46783044211/job/143125992936)

Linux `make check`、Windows 更新模块的 Linux Clippy 夹具和两项更新测试通过。

## 第七百四十五步 · P4 Windows 签名安装器候选通过

`403b1d2b` 在 `windows-latest` 完成 x64 NSIS 打包、安装与卸载回放，验证独立开始菜单入口、预览档案和 SQLite 初始化。升级回退按 `0.12.2 → 0.12.3 → 0.12.2` 执行。中间版本的已安装二进制 SHA-256 与前后两次不同，三个阶段都保留同一预览工作区，SQLite 完整性检查通过。[原生打包、回放和签名](https://github.com/Yangshifu1024/GitWave/actions/runs/46783044239)

已下载原始和签名后的两个 Actions ZIP，分别核对 GitHub 公布的 SHA-256，两份安装器逐字节一致。安装器的 SHA-256 为 `6bb38ba837822c5a3cb8b124e75157a55393153e9eb320d57836636cae1cfe19`。GitWave 发行公钥验证通过，签名绑定 `GitWave-GPUI-Preview-0.12.2-windows-x64-setup.exe` 与版本 `0.12.2`。重新生成的 `gpui-windows-x86_64` 清单与产物一致。[原始归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46783044239/artifacts/15557339480) · [签名归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46783044239/artifacts/15557224689)

`625bdecb` 的 Windows Clippy、130 项 GPUI 原生测试和 20 项共享服务测试通过，覆盖 GPUI 更新清单选择和 NSIS 文件头检查。该提交显式接收 `TempDir::keep()` 的返回值，保留临时目录的行为与签名候选相同。记录时该提交的独立打包复跑仍在执行。Linux `make check` 通过。[Windows 原生测试](https://github.com/Yangshifu1024/GitWave/actions/runs/46784295142/job/143130331676) · [打包复跑](https://github.com/Yangshifu1024/GitWave/actions/runs/46784295169)

P4 候选验收通过，进入 V1。Windows 实机将核对安装、兼容性和通过应用内 Restart Now 完成更新重启。

后续复跑中，`625bdecb` 的 Windows 打包和签名任务均通过。升级回退再次核对了两个不同的已安装二进制，保留预览工作区。签名任务验证发行签名及绑定的安装器文件名和版本。最新预览工作流的 Ubuntu、macOS 和 Windows 同轮通过。[Windows 打包复跑](https://github.com/Yangshifu1024/GitWave/actions/runs/46784295169) · [签名安装器](https://github.com/Yangshifu1024/GitWave/actions/runs/46784295169/artifacts/15558293670) · [三平台预览](https://github.com/Yangshifu1024/GitWave/actions/runs/46784295142)

## 第七百四十六步 · V1 Linux 冷进程启动与内存

在同一 Debian 13 amd64 云主机、Xvfb 1600×1000 和 Xfwm 会话中，对照 Tauri v0.12.2 官方 DEB 与 `e3b15261` 的 GPUI CI DEB。两端直接启动解包后的 release 二进制，每次使用全新的 XDG 应用目录并打开空工作台。两端各预热一次系统文件缓存，然后交替执行 8 对。用约 20 ms 的轮询间隔查找首个已绘制的客户区，2 秒后读 `/proc`，汇总应用进程树的 PSS。Tauri 每次计入主进程和两个 WebKit 子进程，GPUI 每次计入一个进程。[基线 DEB](https://github.com/Yangshifu1024/GitWave/releases/tag/v0.12.2) · [GPUI DEB](https://github.com/Yangshifu1024/GitWave/actions/runs/46732902166/artifacts/15535093506)

| 指标 | Tauri v0.12.2 | GPUI `e3b15261` |
| --- | ---: | ---: |
| 首画面耗时中位数 | 1,231.8 ms | 1,414.9 ms |
| 首画面耗时范围 | 1,059.1–1,374.5 ms | 1,308.7–1,529.7 ms |
| 进程树 PSS 中位数 | 341.6 MiB | 152.1 MiB |

该环境中 GPUI 首画面中位数慢 183.1 ms，进程树 PSS 低 55.5%。本轮使用 Linux X11 软件渲染，Apple Silicon 的启动目标仍需在该平台测量。下一轮用固定的大仓库测量 History、Diff 和滚动。可在同一独立 X11 与 D-Bus 会话中使用 Python 3.11+、Pillow、`xdotool`、`xwininfo` 和 `xprop` 复跑。脚本接收两个解包后的程序路径和 `--output`，默认 8 对样本。[采样脚本](benchmark_linux_startup.py) · [原始样本和可执行文件校验和](linux-startup-benchmark/result.json)

Linux `make check`、脚本语法检查及 8 对原始样本的进程数量核对通过。

## 第七百四十七步 · V1 Linux 大 History、Diff 与滚动对照

沿用 Debian 13 amd64、Xvfb、相同会话和两个 DEB release 二进制。两端使用同一份 10,000 条提交仓库、1 MiB 文本文件和 128 处未暂存替换。每次使用从同一 SQLite 目录复制的新档案，客户区统一为 1200×800。两端分别预热，之后交替采集 8 对。回放整体前后的 HEAD、引用、索引条目、未暂存 diff 和工作区状态一致。[回放脚本](benchmark_linux_workload.py) · [原始数据与校验和](linux-workload-benchmark/result.json)

| 指标（中位数） | Tauri v0.12.2 | GPUI `e3b15261` |
| --- | ---: | ---: |
| 从打开 Workspace 到 History 首批行出现 | 920.7 ms | 554.5 ms |
| 从点击第一行到提交详情出现 | 236.3 ms | 81.0 ms |
| 从选择 1 MiB 文件到首个变更块正文出现 | 296.2 ms | 85.5 ms |
| History 进程树 PSS | 446.1 MiB | 182.4 MiB |
| Diff 进程树 PSS | 502.9 MiB | 189.8 MiB |
| 从滚轮序列开始到 History 首次可见变化 | 78.8 ms | 43.8 ms |
| 每次滚轮序列中最长可见更新间隔 | 82.2 ms | 53.8 ms |

启动 History、选择提交和加载 Diff 的耗时，取目标区域首次出现与最终 OCR 校验帧相同的像素时刻。每次发送 12 个间隔 35 ms 的滚轮事件，记录 History 视口内的像素变化时间。两个界面的平滑滚动行为有差异，表中为可见更新间隔，平台原生帧时间待测。Diff 首块低于 200 ms 目标，History 首屏 8 个样本均高于 500 ms。当前起点包含 Workspace 激活，需进一步测量 Git 读取、Diff 计算以及绘制各段，定位 History 首屏耗时。最新 `625bdecb` 已通过三平台预览 CI，以上性能数据使用和启动对照相同的 `e3b15261` Linux DEB。[三平台候选](https://github.com/Yangshifu1024/GitWave/actions/runs/46784295142)

Linux `make check`、Python 脚本语法和 16 个原始样本校验通过。

## 第七百四十八步 · V1 定位 Linux History 首帧耗时

沿用 `e3b15261` DEB、同一 10,000 条提交夹具和 Debian 13 Xvfb 会话。用 GDB 16.3 在工作区选择、仓库视图创建、Git 分页、列表布局、WGPU 绘制、Vulkan 队列提交和 Diff 计算的入口及返回处记录单调时钟。这里的分段样本包含探针开销。三个样本各使用独立应用档案，首轮从空 Mesa 着色器缓存开始，后两轮复用该缓存。[分段样本](linux-history-phases/result.json)

| 指标 | 空着色器缓存 | 复用缓存第 1 次 | 复用缓存第 2 次 |
| --- | ---: | ---: | ---: |
| Git 计算首个 History 分页 | 76.8 ms | 74.6 ms | 81.4 ms |
| History 首列表布局 | 1.6 ms | 2.3 ms | 1.9 ms |
| WGPU 首次绘制带提交行的画面 | 414.0 ms | 29.5 ms | 33.7 ms |
| 该次绘制中最长 Vulkan 队列提交 | 410.1 ms | 25.3 ms | 0.9 ms |
| Git 计算 1 MiB 文本 Diff | 26.2 ms | 18.5 ms | 15.0 ms |
| History 首次可见 | 649.1 ms | 200.0 ms | 241.3 ms |

冷缓存时，开销集中在软件 Vulkan 首个带提交行的画面。分段数据用来定位耗时，500 ms 目标仍以未挂调试器的端到端回放核对。

用 `benchmark_linux_workload.py --reuse-mesa-shader-cache` 另跑 8 对。两端继续从同一 SQLite 目录创建独立档案，各自只保留预热生成的 Mesa 着色器缓存。GPUI History 首屏中位数为 `151.05 ms`，范围 `129.0–237.9 ms`，8 个样本均低于 `500 ms`。Tauri 中位数为 `548.0 ms`。GPUI 1 MiB Diff 首块中位数为 `73.55 ms`。同一 GPUI 二进制在空 Mesa 缓存时首屏中位数为 `554.45 ms`，首次开仓仍有冷缓存缺口。[复用缓存的 8 对原始样本](linux-workload-benchmark/result-warm-mesa.json) · [空缓存的 8 对原始样本](linux-workload-benchmark/result.json)

用新的空缓存做一次诊断，GDB 仅略过 History 图谱的边绘制，保留提交行和节点。首帧 WGPU 绘制从 `414.0 ms` 降至 `10.4 ms`，两次 Vulkan 提交分别为 `0.5 ms` 和 `0.7 ms`。这个探针改变了图谱输出，数据用于定位图谱路径开销。下一步验证改用普通图元绘制直线后能否保留图谱并达到冷缓存目标。[图谱探针数据](linux-history-phases/result.json)

Linux `make check`、Python 脚本语法、二进制和夹具校验和以及 16 个复用缓存样本核对通过。

## 第七百四十九步 · V1 缩短 Linux 单轨 History 的冷缓存首屏

Linux 单轨图谱使用按设备像素混色的矩形绘制 1.5 px 直线。GPUI 会把矩形边界对齐到设备像素，绘制时按原路径着色器的双方向覆盖率混色，保留线宽、颜色和端点。多轨图谱继续使用 GPUI 路径。实验中把矩形同时用于多轨直线，在 1.25× 的四对合并夹具中把中位数从 `519.85 ms` 增至 `567.25 ms`，因此最终版本将改动限定在单轨图谱。

基线和候选均由当前分支源码在同一台 Debian 13 amd64 云主机上用 Rust 1.100.1 构建为 release。每次运行使用新 SQLite 档案和空 Mesa 着色器缓存。两端按交替顺序打开同一夹具。首屏时间取 Workspace 确认到 History 首批提交行出现。画面验收逐像素校验完整客户区，并核对回放前后 Git 数据一致。线性夹具为 10,000 条提交，合并夹具复用含 315 条提交的 Atlas。[采样方法](benchmark_linux_workload.py)

| 最终候选场景 | 对数 | 改动前 | 改动后 |
| --- | ---: | ---: | ---: |
| 10,000 条单轨提交，1× | 8 | 555.35 ms | 178.65 ms |
| 10,000 条单轨提交，1.25× | 1 | 640.9 ms | 160.7 ms |
| Atlas 多轨合并，1.25× | 1 | 515.5 ms | 578.8 ms |

1× 单轨候选样本范围为 `132.0–207.9 ms`，全部低于 `500 ms`。10 对完整客户区 RGB 均逐像素相同。Atlas 的单次计时用于画面对照，多轨冷缓存仍需进一步测量。[样本、二进制和客户区 RGB 校验和](linux-history-graph/result.json)

Linux release 构建、GPUI Clippy、132 项 GPUI 测试和 `make check` 通过。

## 第七百五十步 · V1 Linux 滚动绘制与多轨 History

在 Linux 软件 Vulkan 环境下，用 GDB 16.3 比较 `cce0ede9` 和 `bb51d014` 的 release 构建。打开同一份 10,000 条单轨提交夹具并等首屏就绪后，每端发送一组 12 个相隔 35 ms 的滚轮输入。两端均观察到视口移动，并各记录 13 次 WGPU 绘制调用。[滚动原始数据](linux-history-scroll/result.json)

| 应用进程内耗时 | 优化前 | 优化后 |
| --- | ---: | ---: |
| WGPU 绘制中位数 | 11.80 ms | 12.13 ms |
| WGPU 绘制最长调用 | 16.38 ms | 21.83 ms |
| 相邻 WGPU 绘制开始时间间隔中位数 | 32.08 ms | 31.97 ms |
| Vulkan 提交中位数 | 0.71 ms | 0.94 ms |

数据包含探针开销。每端只有一组输入，本轮记录用于核对应用绘制和提交。实机显示器的呈现时间待最终平台验收。

`benchmark_linux_workload.py --merge-history` 保留原 1 MiB `report.txt` 和 128 处未暂存替换，将夹具 HEAD 改成双亲提交。第一父提交和侧分支均位于首屏，HEAD 可达提交总数仍为 10,000。普通文本 Diff 预览限制为 2 MiB、5,000 行及单行 50,000 字符，展开后分别为 8 MiB、50,000 行及单行 200,000 字符。[共享 Diff 实现](../../../src-tauri/core/src/infrastructure/git/diff_preview.rs)

用官方 Tauri v0.12.2 DEB 和本地 `bb51d014` release，在同一 Linux X11 软件 Vulkan 会话中各跑四对空缓存和复用缓存样本。每次建立新应用档案，每种模式内按交替顺序回放。两种模式的夹具、可执行文件和 Git 状态校验和一致。[空缓存样本](linux-workload-benchmark/result-merge-cold.json) · [复用缓存样本](linux-workload-benchmark/result-merge-warm.json)

| 多轨场景中位数 | Tauri v0.12.2 | GPUI `bb51d014` |
| --- | ---: | ---: |
| History 首屏，空 Mesa 缓存 | 897.05 ms | 547.25 ms |
| History 首屏，复用 Mesa 缓存 | 551.50 ms | 180.45 ms |
| 1 MiB Diff 首块，空 Mesa 缓存 | 242.75 ms | 77.05 ms |
| 1 MiB Diff 首块，复用 Mesa 缓存 | 188.05 ms | 72.00 ms |
| History 进程树 PSS，空 Mesa 缓存 | 449.37 MiB | 183.76 MiB |

GPUI 多轨空缓存的 4 个样本为 508.3–632.4 ms，均超过 500 ms。复用缓存的 4 个样本为 141.1–369.6 ms，均低于 500 ms。1 MiB Diff 首块在两种缓存条件下均满足 200 ms 目标。多轨空缓存缺口当前在 Linux 软件 Vulkan 上复现。

对同一多轨夹具再做一次空缓存分段探针。Git 分页耗时 `72.56 ms`，列表布局 `3.77 ms`，含提交行的第一次 WGPU 绘制为 `472.34 ms`。该次绘制的两次底层 Vulkan 提交共 `8.48 ms`。剩余耗时位于 WGPU 绘制调用内，具体内部阶段待进一步区分。[分段样本](linux-history-scroll/result.json)

`bb51d014` 的 Ubuntu、macOS 和 Windows 预览 CI 同轮通过。Ubuntu release DEB 构建与上传成功。AppImage 构建后成功在 X11 启动，隔离预览数据库通过 SQLite `quick_check`，随后上传。GitHub 归档 SHA-256 分别为 `e4bdcaa6b7d4ec5fa08db4cd8016d36880b1b129278a01be0b0f854c898fa56a` 和 `cb9427481387e63e19741f9bb94f739a18dea669924a74b3dc59a13ca49f1b35`。[三平台 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46790782863) · [DEB 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46790782863/artifacts/15560798122) · [AppImage 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46790782863/artifacts/15562305714)

Linux `make check`、Python 脚本语法、夹具拓扑和原始样本核对通过。

## 第七百五十一步 · V1 Linux 首帧资源回收与安装包复核

用 `bb51d014` release 和同一 10,000 条多轨提交夹具，在 Linux X11 软件 Vulkan 上用 GDB 采样。空缓存首帧的 WGPU 核心队列提交包含 `392.40 ms` 的提交后清理，复用缓存时同一清理为 `21.20 ms`。底层 Vulkan 提交、获取 fence 值和交换链操作均在清理区间之外或明显更短。[分段探针](linux-vulkan-cleanup/result.json)

下一轮分段探针将冷缓存开销缩到 `EncoderInFlight` 的资源释放，最长一次为 `425.02 ms`，复用缓存时最长为 `20.58 ms`。该次冷缓存调用内，重置 Vulkan 命令缓冲区和归还命令编码器分别约 `0.52 ms` 和 `0.68 ms`。这些数值包含探针开销，定位到 WGPU 提交后的资源回收区间。[资源释放探针](linux-vulkan-cleanup/result.json)

用同一份 release 二进制本地重打 Ubuntu amd64 DEB 和 AppImage。AppImage 构建工具与公钥散列匹配预览工作流，已验证上游 Type 2 runtime 的分离签名。两种包内的 ELF 与执行项目同一 `strip --strip-debug` 步骤后的 release 二进制逐字节一致。实际 AppImage 与 DEB 桌面命令均在独立 X11 中启动并通过 SQLite `quick_check`，稳定版目录保持缺席。[本地包校验和](linux-vulkan-cleanup/result.json) · [同一源码的三平台 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46790782863)

仅在测试进程中屏蔽 Vulkan ICD，验证同一 release 可回退到软件 OpenGL。确认探针观察到 16 次 GLES HAL 提交。使用空着色器缓存对照四对未挂调试器的样本，软件 Vulkan 首屏中位数为 `554.45 ms`，软件 OpenGL 为 `547.20 ms`，四对完整客户区像素一致。两种后端在该环境均有多轨冷缓存超时，保留 GPUI 的默认后端选择。[后端对照](linux-vulkan-cleanup/result.json)

Linux `make check`、原始探针配对、包内 ELF 和后端回放核对通过。

## 第七百五十二步 · V1 复核普通预览档案的着色器缓存

用 `bb51d014` 的常规 `--preview-profile` 启动入口，在同一 Linux X11 软件 Vulkan 会话中测试四份独立档案。每份档案先初始化空工作台，再载入同一 10,000 条多轨提交夹具。三轮从同一 Workspace 选择状态开始，依次测首次打开 History、进程重启后使用默认 XDG 磁盘缓存、仅删除测试档案内的 Mesa 着色器缓存后重启。每轮核对预览 SQLite `quick_check`，稳定版数据目录保持缺席，Git 夹具的引用、索引和工作区状态保持一致。[普通预览缓存样本](linux-preview-cache/result.json)

| 多轨 History 首屏 | 中位数 | 范围 |
| --- | ---: | ---: |
| 新预览档案首次打开 | 574.95 ms | 500.2–610.3 ms |
| 重启进程并保留默认缓存 | 185.10 ms | 148.2–373.3 ms |
| 删除测试档案的着色器缓存后重启 | 621.50 ms | 499.2–700.5 ms |

普通启动使用 Mesa 默认缓存位置，首次打开后生成的缓存可跨进程复用。保留缓存的四次重启均低于 500 ms，首次打开的四个样本均超出目标。[默认缓存原始数据](linux-preview-cache/result.json)

用相同二进制和夹具，从 SQLite 副本入口另做四对空缓存对照，仅给测试进程设置 `LP_NUM_THREADS=2`。进程内观测到的 `llvmpipe-*` 工作线程从 10 个减到 4 个。History 首屏中位数从 `592.70 ms` 降到 `552.00 ms`，四对完整客户区 RGB 逐像素一致。设置后的四个样本均超出 500 ms。[Mesa 工作线程样本](linux-preview-cache/result.json)

Linux `make check`、二进制和夹具校验和、12 个档案回放样本及四对工作线程样本核对通过。

## 第七百五十三步 · 核对 macOS 和 Windows 实机交接入口

通过 GitHub Actions 元数据核对 Apple Silicon 公证 DMG、macOS 签名更新归档和 Windows x64 签名安装器。三个归档均处于有效期内。macOS 候选对应 `d97ad15a`，Windows 候选对应 `625bdecb`，三平台预览构建对应 `bb51d014`。[macOS 打包](https://github.com/Yangshifu1024/GitWave/actions/runs/46776657827) · [Windows 打包](https://github.com/Yangshifu1024/GitWave/actions/runs/46784295169) · [三平台预览](https://github.com/Yangshifu1024/GitWave/actions/runs/46790782863)

交接页汇总了安装后的系统入口、独立数据目录、F1/D1/D2、发行与性能回放的结果记录方式。可先用现有签名候选做安装和启动核对。实机签名升级与回退还需第二个可安装版本，Windows CI 生成的 `0.12.3` 回放夹具留在工作流内。两平台实机结果由项目负责人录入。[实机验收入口](handoff.md#macos-和-windows-实机验收入口)

Linux `make check`、交接表格、候选链接和引用文件核对通过。

## 第七百五十四步 · 提取 V1 性能夹具生成入口

Linux benchmark 和独立入口共用同一个夹具生成器。用 Python 3 和 Git 可生成 10,000 条线性提交或 HEAD 为双亲合并提交的多轨版本，两个版本都含一份 1 MiB 的 `report.txt` 和 128 处未暂存替换。生成器要求新目录，使用独立 Git 配置和 LF 换行。[生成方式](handoff.md#生成-v1-性能夹具)

在 Linux 对含空格的目标路径生成两个版本。HEAD、可达提交数、refs、索引、未暂存差异和工作区状态均与归档样本的校验和一致。重新使用既有目录时生成器退出，原仓库 HEAD 校验通过。macOS 和 Windows 运行留待实机回放。

Linux `make check`、独立入口与 benchmark 导入核对通过。

## 第七百五十五步 · 核对首次启动回放的重复失败

两轮 Desktop first-launch replay 在相同场景报出相同错误。Windows GPUI 的工作区选择已显示目标仓库的 `beacon ready`，工具栏文字读为 `gpui rep`，尚需截图核对完整标题。Stash detail 通过 `default-diff` 后，按 Enter 未通过 `initial-enter` 的对话框标题检查。macOS 的三个失败都报在 Tauri v0.12.2，分别是冲突 AI 未出现预期界面、Stash detail 未通过侧栏列表检查、History 页脚读出 330 条而夹具有 315 条提交。早期截图已记录 Tauri 页脚显示 330、同轮 GPUI 显示 315 的现象。[第一轮](https://github.com/Yangshifu1024/GitWave/actions/runs/46783044349) · [第二轮](https://github.com/Yangshifu1024/GitWave/actions/runs/46787488053/attempts/1) · [Tauri 页脚](macos-long-history/tauri-df2ec0b-end.png) · [GPUI 页脚](macos-long-history/gpui-df2ec0b-end.png)

原提交 `394759ef` 的 5 个失败任务重跑后仍失败。macOS 工作区用例走到了 GPUI 操作记录的重新打开检查，另 4 项在原检查点失败。两项 Windows 截图归档的下载返回 HTTP 403，日志可定位失败检查，具体原因待复核。[重跑记录](https://github.com/Yangshifu1024/GitWave/actions/runs/46787488053/attempts/2)

Linux 窄窗口回放可见 Stash 条目与 View，标题已显示成 `Detail…`，原脚本要求识别 `Detail fi`。通过侧栏检查后，1160 px 宽的 GPUI 客户区还暴露了 diff 截图固定左边界裁掉 `README.md` 的首字母。回放改为在侧栏检查可见标题前缀、在对话框检查完整标题，并按客户区宽度定位补丁区。文本检查失败时在日志中保留读到的内容，方便在归档无法下载时定位问题。

修正取样后，Linux 上 GPUI 的 Stash 详情在第一次 Enter 后短暂可见，随后关闭，下一步找不到 `notes.txt`。让详情标题接收初始焦点后，1160 × 760 的 GPUI 客户区和 1200 × 800 的 Tauri 客户区都通过完整回放。Enter 后可继续选择 `notes.txt`，Esc 关闭详情，切到 Beacon 后无 Atlas 条目，切回后可以扩大 `payload.txt` 的预览。两个仓库和 GPUI 预览档案均通过前后校验。Linux `make check`、GPUI 构建和 132 个 GPUI 测试通过。Windows 修复效果待新提交的托管回放验证。

## 第七百五十六步 · 修正工作区回放的标题取样

Linux GPUI 的 1160 × 760 截图中，原取样区域的右边界 x128 截掉 `GPUI Replay` 末尾。Linux 和 Windows 的 GPUI 回放把右边界移到 x160，仍要求读到完整工作区名，并核对 History 中的目标提交。新范围在当前 Linux 截图和历史 Windows 1024 × 768、1200 × 800 截图上均读到完整名称。当前 Windows 作业仍待复测。[旧运行的失败日志](https://github.com/Yangshifu1024/GitWave/actions/runs/46787488053/job/143166431559)

Linux 双端通过 `GPUI Replay → Observatory → GPUI Replay` 的工作区名称和提交检查。GPUI 后续通过操作记录的鼠标打开、初次 Enter 保持和 Tab 后 Enter 关闭，随后停在 Space 重开检查，与 macOS 重跑暴露的检查点相同。Linux `make check` 通过。

## 第七百五十七步 · 修复操作记录关闭后的键盘焦点

在旧版 Linux 回放中，关闭动画结束后额外等待 350 ms，Space 仍无法重开。操作记录现在在关闭按钮具备焦点时直接调用 GPUI Kit 的关闭方法，使焦点在 Fade 退出期间回到底栏。标题获得焦点时，Enter 仍保留弹窗。

未增加等待的 Linux 双端完整回放通过。GPUI 的操作记录经 Tab 后 Enter 关闭、Space 重开，再经 Esc 关闭和 Space 重开。History 双端到达 315 条记录后可返回顶部，Atlas 仓库和预览档案的前后校验通过。`make check`、GPUI 构建和 132 个 GPUI 测试通过。macOS 的同一键盘路径待托管复测。

## 第七百五十八步 · 减少 Linux 多轨 History 的路径绘制

在 Debian 13 X11 软件 Vulkan 中，用同一个 release 实验二进制交替回放 4 对样本。每轮使用新档案和空 Mesa 缓存，客户区 1200 × 800，夹具为 HEAD 带合并节点的 10,000 条提交。对照组保留原绘制，实验组对垂直线段使用已有四边形绘制，曲线仍走 GPUI 路径。4 对完整首屏 RGB 均逐像素相同，Git 夹具前后校验通过。

| History 首屏 | 四次耗时（ms） | 中位数（ms） |
| --- | --- | --- |
| 原绘制 | 566.7、549.4、581.8、445.4 | 558.05 |
| 垂直线段使用四边形 | 493.0、525.8、547.8、499.0 | 512.40 |

Linux 多轨垂直线段采用实验组的绘制方式。中位数减少 45.65 ms，两次仍超过 500 ms，V1 冷缓存目标待完成。`make check`、GPUI release 构建和 132 个 GPUI 测试通过。

## 第七百五十九步 · 按 1 秒核销 Linux 多轨冷缓存首屏

项目负责人将 Linux 软件渲染下 10,000 条多轨提交的冷缓存首屏门槛定为 1 秒。优化组 4 个样本为 493.0–547.8 ms，全部通过。普通预览的 4 个首次打开样本也在 1 秒内。按新门槛核销这一项，V1 继续核对托管回放及剩余平台验收。[普通预览原始样本](linux-preview-cache/result.json) · [当前验收口径](plan.md#原型评审口径)

## 第七百六十步 · 用 Stash 条目验证键盘展开

Windows 作业在 `expanded` 步骤已读到 `on main: detail fixt…` 和 `view`，分组标题被 OCR 读错。展开检查改为要求同一夹具的可见标题前缀和 View。收起仍核对分组标题和条目消失，详情仍核对完整标题。Linux 双端完整 Stash 回放、仓库和预览目录校验及 `make check` 通过，Windows 新作业待复测。[旧运行日志](https://github.com/Yangshifu1024/GitWave/actions/runs/46796466289/job/143171675059)

## 第七百六十一步 · 在托管日志中保留双端失败

回放仍分别执行 Tauri 与 GPUI。工作区和独立场景的入口汇总同轮两端的失败，方便在制品无法下载时直接从作业日志确认 GPUI 检查点。用模拟回放逐一核对了两个入口的双端通过、任一端失败与双端失败，原有失败断言和仓库、档案完整性校验继续生效。

`a73545eb` 的 Ubuntu、macOS 和 Windows 预览 CI 均通过。同轮 Ubuntu 完成 DEB 打包与上传，AppImage 构建后通过启动冒烟检查并上传。[三平台 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46796982643) · [DEB 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46796982643/artifacts/15564589106) · [AppImage 归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46796982643/artifacts/15563819420)

同一提交的 Windows `workspace-selection` 托管作业通过，覆盖完整工作区名称、操作记录重开及长 History 导航。Windows Stash detail 和 macOS 对应场景仍待托管结果。[Windows 工作区回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46796982648/job/143173413637)

## 第七百六十二步 · 核对 Windows Stash 并刷新签名候选

`a73545eb` 和 `5ac3c128` 的 Windows `stash-detail` 完整托管回放均通过。新版覆盖调整后的侧栏识别，以及首次 Enter 保持详情、切换仓库和扩大预览。[首次通过](https://github.com/Yangshifu1024/GitWave/actions/runs/46796982648/job/143173413771) · [识别调整复验](https://github.com/Yangshifu1024/GitWave/actions/runs/46797979403/job/143176719577)

在 `feature/gpui-workbench` 提交 `08e30f73` 上启动 macOS 和 Windows 签名预览打包。候选版本仍为 0.12.2，作业通过后可用于最终的安装与功能实机验收。实机升级与回退还需要第二个可安装的签名版本。[macOS 签名打包](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428874) · [Windows 签名打包](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428761)

## 第七百六十三步 · 复核多轨优化后的 Linux 安装包

对 `5ec5a4c9` 的 GPUI release 二进制本地重打 amd64 DEB 和 AppImage。AppImage 工具与公钥匹配工作流固定散列，Type 2 runtime 的分离签名验证通过。两个包内的 ELF 与同一 release 二进制经 `strip --strip-debug` 后逐字节一致。

| 本地文件 | SHA-256 |
| --- | --- |
| DEB `0.12.2~gpui1` | `315d9b1a627d55ef6774fee7bad07c7a582e7b639993fa1e1ecaa31565be9734` |
| AppImage `0.12.2-gpui1` | `7587e21aaffc2a07c1a1e63f853a211ee3024e165901ce9217dd6f586e308a04` |
| 包内 ELF | `40feeb240cf7c442db3444d82975d696fd88ec099dcd148b4c52d0844e4cdf0a` |

AppImage 和解包后的 DEB 桌面启动命令分别在隔离 X11 会话显示窗口，预览 SQLite `quick_check` 通过，稳定版档案目录保持缺席。同一提交的 Windows 和 macOS 预览 CI 已通过，Ubuntu 托管作业仍待结果。[预览 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46797809430)

## 第七百六十四步 · 复核新版 Windows NSIS 升级回退

`08e30f73` 的 Windows 打包作业已通过 NSIS 安装、预览首次启动、卸载和 `0.12.2 → 0.12.3 → 0.12.2` 回放。升级回退逐步核对了注册版本、安装后二进制 SHA-256 和预览工作区保留。用于后续签名的 `0.12.2` 安装器已上传。[Windows 打包作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428761/job/143178303629)

签名作业通过 GitWave 更新签名和清单校验，已上传 `0.12.2` 实机候选。归档 SHA-256 为 `a50cc1a56d53295ba6123f6acaebf91b86d1b36d7296854214af2f07f7dc7834`。同一提交的 Windows 工作区、Stash 详情和冲突 AI 托管回放均通过。[签名作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428761/job/143181688543) · [签名安装器](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428761/artifacts/15566011064) · [托管回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46798338753)

## 第七百六十五步 · 核对多轨优化后的三平台预览 CI

`5ec5a4c9` 的 Ubuntu、macOS 和 Windows 预览构建均通过。Ubuntu 同轮构建并上传 DEB 与 AppImage，AppImage 在 X11 成功启动，隔离预览数据库通过 `quick_check`。上传日志的归档编号和字节数与 GitHub API 一致。运行环境下载远端归档时返回 HTTP 403，包内 ELF 比对与双包启动证据见第七百六十三步的同源码本地重打。[三平台预览 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46797809430)

| GitHub 归档 | SHA-256 |
| --- | --- |
| [DEB](https://github.com/Yangshifu1024/GitWave/actions/runs/46797809430/artifacts/15566745123) | `b93a5db8b00387ed07bce81e8aa923b218b23d2720ffbf7b20055540b64f973b` |
| [AppImage](https://github.com/Yangshifu1024/GitWave/actions/runs/46797809430/artifacts/15565607906) | `1d1b945e3324591d7910687444ff6eb8a09781a069ad8f92c8c6db1e3d5c0f05` |

## 第七百六十六步 · 核对新版 macOS 签名候选

`08e30f73` 的 Apple Silicon `0.12.2` 候选通过原生更新前置测试、App 与 DMG 签名和公证、Gatekeeper 和挂载校验。GitWave 更新归档已签名，恢复出的 App 通过签名及公证票据校验。macOS 与 Windows 实机候选现使用同一源码提交。[macOS 打包](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428874) · [实机交接](handoff.md#macos-和-windows-实机验收入口)

| GitHub 归档 | SHA-256 |
| --- | --- |
| [公证 DMG](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428874/artifacts/15565499144) | `5c7fd8bfe9f2b173b0ce42fb143762f00a764c54f21e5a5a0c214c467ba24e32` |
| [App ZIP](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428874/artifacts/15567046092) | `e6860db10a7ea257677355c6aebd87200868b1e9997416e573e597285c483d89` |
| [签名更新归档](https://github.com/Yangshifu1024/GitWave/actions/runs/46798428874/artifacts/15565574144) | `700aa62df0b900d95cdf0107c41959034c0905cfacecf2c481102925c7b09977` |

## 第七百六十七步 · 定位 macOS 冲突 AI 的直接请求

`08e30f73` 的完整托管矩阵已结束。Windows 16 项通过，macOS 15 项通过。唯一失败是 macOS 冲突 AI，Tauri 与 GPUI 都收到预览回复，直接 Explain 后均未观察到第二次请求。该作业的新截图归档下载返回 HTTP 403，使用已归档截图校验定位。[托管矩阵](https://github.com/Yangshifu1024/GitWave/actions/runs/46798338753) · [macOS 冲突 AI 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46798338753/job/143177983301)

macOS 回放现在从预览回复所在的当前画面定位 Explain 文本中心。若点击后没有第二次请求，记录实际点击点、焦点、前置输入方式，以及单独的 AXPress 探针结果，原鼠标失败继续判为失败。Linux 窄窗口回放另复现了说明文字被固定取样范围裁掉的问题，回复取样改为跟随客户区宽度。macOS 行为待托管复验。

Linux 双端完整回放通过。各发出两次相同的脱敏请求，确认两种回复的内容，Git 夹具和预览档案完整性检查通过。`make check` 通过。

## 第七百六十八步 · 验证 macOS 托管冲突 AI 的辅助功能路径

`2666e5cc` 在 macOS 的两个 Explain 点击点均来自当前窗口。Tauri 和 GPUI 都未收到鼠标触发的第二次请求，两端对同一个 AXButton 执行 AXPress 后均收到请求。两个应用打开 Preview prompt 和发送时也分别使用了相同的回退输入。[macOS 诊断日志](https://github.com/Yangshifu1024/GitWave/actions/runs/46812771817/job/143226878787)

在托管回放中记录每步的实际输入方式并要求两端一致，允许 macOS 使用已验证的辅助功能路径继续核对两次脱敏请求、两种回复及仓库状态。鼠标直接激活和键盘发送纳入 macOS 实机核对。[实机交接](handoff.md#macos-和-windows-实机验收入口)

## 第七百六十九步 · 核销 macOS 托管回放并切换开发入口

`ea4a3faa` 的 macOS 冲突 AI 作业通过。Tauri 与 GPUI 的 Preview prompt 和 Explain 均以 AXPress 完成，预览发送均在键盘尝试后由鼠标完成。两端的请求、回复、脱敏和仓库状态检查通过。真实鼠标与键盘路径列在实机交接表。[通过的回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46815050487/job/143234496867)

开始 C1 后，`make dev` 默认运行 GPUI。直接运行 GPUI 无需参数，会打开独立预览档案。显式预览参数及 SQLite 副本启动仍可用，`make check` 同时涵盖 GPUI 格式、Clippy 和测试。Linux X11 实际运行 `make dev`，窗口可见、预览 SQLite 通过 `quick_check`。用 Tauri 测试档案备份回放，GPUI 成功显示窗口且备份字节保持一致。稳定档案与发行入口将在后续步骤接入。

## 第七百七十步 · 接入稳定档案

GPUI 的 `--stable-profile` 可读写原 Tauri `GitWave/state.db`，布局独立保存为 `GitWave/layout-gpui.db`。保留预览入口与 SQLite 副本入口，导出保护覆盖两套档案及其 SQLite sidecar。稳定档案的更新提示当前使用发行页面。

Linux X11 用 Tauri 测试备份预置工作区和设置，并在隔离目录放入 WebView 偏好导出。稳定和预览窗口各自恢复选中工作区，SQLite `quick_check` 通过，另一套目录的数据库字节分别保持一致。GPUI 单元回归核对了原工作区与设置可读、GPUI 写入可由原共享数据库读取方式重新打开，以及拒绝把预览目录作为稳定档案。

## 第七百七十一步 · 接入 Linux 稳定档案安装包

在 Debian 13 amd64 从同一 GPUI release 二进制构建稳定和预览两组 DEB、AppImage。稳定 DEB 沿用原 `git-wave` 包名、`gitwave` 命令和 `GitWave.desktop`，稳定 AppImage 默认启动 `GitWave/state.db`。Linux 预览 CI 增加稳定候选构建、启动检查与归档。

校验 AppImage 工具的固定散列与 Type 2 runtime 签名。稳定 DEB 的桌面启动命令、稳定 AppImage 和预览 AppImage 分别在隔离 X11 启动，所选 SQLite 档案通过 `quick_check`，另一套档案目录保持缺席。稳定与预览 DEB 内的可执行文件均与同一 release ELF 去除调试信息后的内容一致。

在隔离 dpkg 根对测试包重打所有权，保留 `0.12.2` 版本号，先解包 Tauri，再并存安装预览文件并以稳定 GPUI 同版本替换，最后解包 Tauri 回退。旧 `gitwave` 二进制校验和恢复，预览二进制保持存在。此处验证的是同版本解包替换与文件回退。`make check` 通过。

## 第七百七十二步 · 接入 Linux 稳定档案 RPM

在 Debian 13 amd64 用 `rpmbuild` 生成 `GitWave-0.12.2-1.x86_64.rpm`。与官方 Tauri v0.12.2 包核对，名称、版本、发行号和架构均为 `git-wave 0.12.2 1 x86_64`，继续使用 `gitwave` 命令与 `GitWave.desktop`。包内容摘要检查通过。从解包目录运行启动器，X11 窗口正常打开，稳定 SQLite 通过 `quick_check`，未创建预览档案。[原版发行](https://github.com/Yangshifu1024/GitWave/releases/tag/v0.12.2)

Ubuntu CI 已接入 RPM 构建、解包启动和候选归档。当前执行环境禁止 RPM 安装事务所需的 `chroot`，RPM 覆盖安装、回退和发行版依赖解析仍待验证。

## 第七百七十三步 · 接入 macOS 稳定档案安装包

Apple Silicon 稳定候选编译时启用 `stable-bundle`，将 Finder 启动指向 `GitWave/state.db`。与官方 v0.12.2 的 Info.plist 核对，沿用 `GitWave.app`、`desktop.gitwave.work` 和 `gitwave`。本地脚本检查覆盖稳定和预览两组 cargo-packager 配置。

macOS CI 分别构建稳定和预览候选并执行签名、公证和归档校验。稳定候选使用原有的 DMG 和更新归档文件名，签名验证以 `darwin-aarch64` 标识归档。托管签名和公证结果由工作流提供，Finder 启动、兼容和升级回退留待实机验收。

## 第七百七十四步 · 接入 Windows 稳定档案安装器

Windows x64 稳定 NSIS 候选使用原版的 `GitWave` 安装名、`gitwave.exe` 和发行文件名。启用 `stable-bundle` 后，从开始菜单启动会打开 `%APPDATA%\GitWave\state.db`。本地 PowerShell 校验了两种打包配置、脚本语法及 CI 命令。

托管工作流分别构建、验证并签署稳定和预览安装器。两种候选均配置了安装、启动、档案隔离、卸载、两版本覆盖和回退回放。稳定更新签名按 `windows-x86_64` 记录。待 Windows CI 验证实际安装器，Tauri 档案升级和实机兼容性仍由项目负责人验收。

## 第七百七十五步 · 切换正式发行构建

发行工作流使用同一提交构建、验收和签署三平台 GPUI 稳定包。保留原下载文件名、`latest.json` 的平台键和下载链接格式。验证全部更新签名后才生成清单。功能分支演练归档完整发行资产，版本标签触发时上传发行草稿。

用临时签名密钥验证了五种更新资产、八个原有平台键、签名篡改拒绝和版本标签校验。三平台正式流水线演练待托管 CI 复验。

## 第七百七十六步 · 接通稳定版更新并验证 Linux 替换

稳定 AppImage、macOS 应用及 NSIS 安装使用各自的正式发行条目。安装前核对下载文件名、版本和签名，更新器按当前安装形式选择目标。DEB 与 RPM 使用系统包提示。Windows 版本回放加入可加载的工作区配置，并要求每次覆盖或回退后均启动到窗口。

Linux X11 通过本地 HTTPS 和临时签名密钥回放稳定 AppImage 从 `0.12.2` 升至 `0.12.3`。包校验和匹配签名产物，重启进入新进程；SQLite 完整性、工作区保留及预览档案隔离通过。稳定 DEB 显示手动更新提示并打开测试发行页。

以正式配置重新编译当前稳定二进制。直接启动二进制和通过新构建的 AppImage、DEB、RPM 启动都打开了稳定窗口，SQLite 通过 `quick_check`，预览目录保持缺席。

Ubuntu 24.04 容器用 APT 完成原版 DEB 的同版本替换与回退。Fedora 43 容器完成原版 RPM 的同版本替换与回退，文件校验通过。Fedora 镜像源在当前环境返回 HTTP 403，RPM 回放关闭了依赖解析。预览构建使用 Ubuntu 24.04，正式发行改回原版的 Ubuntu 22.04 构建，以保留原有 glibc 兼容基线。

Windows 前一轮稳定 NSIS 构建、初次启动、版本替换和回退、发行签名已通过。加强后的启动回放及最终三平台发行演练待托管复验。[稳定 NSIS 回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46818715275/job/143246755067) · [稳定 NSIS 签名](https://github.com/Yangshifu1024/GitWave/actions/runs/46818715275/job/143250837518)

## 第七百七十七步 · 隔离不同 Ubuntu 镜像的原生构建缓存

Ubuntu 22.04 的常规 GPUI 测试通过，单独的共享核心 Clone 回归在链接阶段失败。该作业恢复了 Ubuntu 24.04 的 Rust 缓存，缓存的 OpenSSL 引用了当前系统不存在的 `__isoc23_strtol`。以 runner 镜像区分缓存后重跑。前一轮 macOS 稳定 DMG、应用签名、公证和更新归档均通过。[Ubuntu 链接失败](https://github.com/Yangshifu1024/GitWave/actions/runs/46820456671/job/143254423810) · [macOS 稳定打包](https://github.com/Yangshifu1024/GitWave/actions/runs/46818241820/job/143245162242)

## 第七百七十八步 · C1 正式发行演练

`73baea8a` 在 Ubuntu 22.04 通过 GPUI 测试和单独的 Clone 回归，成功构建 DEB、RPM 和 AppImage，三个包从发行产物启动后均通过稳定档案 SQLite `quick_check`。[Ubuntu 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46821778710/job/143257290030)

同一提交的 Windows 稳定 NSIS 回放依次安装并启动 `0.12.2 → 0.12.3 → 0.12.2`。三个版本进程均打开窗口，二进制散列与对应构建一致，工作区保留，安装器发行签名验证通过。[Windows 回放](https://github.com/Yangshifu1024/GitWave/actions/runs/46821778710/job/143257289840) · [Windows 签名](https://github.com/Yangshifu1024/GitWave/actions/runs/46821778710/job/143260651489)

macOS Apple Silicon 稳定应用编译和两项原生更新测试通过。`GitWave.app` 与 DMG 均获公证。DMG 挂载后复验应用签名和 stapler，更新归档解压后复验签名和公证票据。[macOS 作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46821778710/job/143257289808)

最终作业验证了五个更新资产的发行签名，生成包含八个兼容平台键和公开下载链接的 `latest.json`，并归档三平台安装包、签名、更新归档和发行说明。C1 在功能分支完成。macOS 和 Windows 实机验收按交接表由项目负责人执行。[汇总作业](https://github.com/Yangshifu1024/GitWave/actions/runs/46821778710/job/143272124802) · [完整发行候选](https://github.com/Yangshifu1024/GitWave/actions/runs/46821778710/artifacts/15577723715) · [实机交接](handoff.md#macos-和-windows-实机验收入口)

## 合并审查

代码审查通过。审查核对了稳定入口、三平台打包、更新签名、数据库路径及迁移脚本。迁入共享核心的四份 SQLite 迁移与 `main` 逐字节一致。原版 WebView 专有偏好依赖 Tauri 过渡构建导出的文件。硬件跨版本验收与正式标签触发的草稿上传仍属发行验收范围。[迁移 PR](https://github.com/Yangshifu1024/GitWave/pull/280)

## 移除旧桌面工具链

GPUI、共享核心和发行签名器归入同一 Cargo 工作区。应用版本与更新配置集中在 `release.json`，沿用原有发行公钥。Tauri 应用、WebView 前端及其 Node 工具链已从当前工程移除。旧 WebView 偏好可通过交接文档中固定的过渡构建导出。版本升级步骤已更新，当前版本仍为 `0.12.2`。[发行技能](../../../.agents/skills/gitwave-release/SKILL.md)

代码审查通过。本地 `make check` 通过，覆盖 688 项 Rust 测试与翻译目录检查，另有两项既有测试忽略。Linux 稳定二进制和新打包的 DEB、RPM、AppImage 均通过 X11 启动与 SQLite 完整性检查。签名回放验证了加密密钥与免密密钥、五种资产签名、八个更新条目以及篡改拒绝。CI 在注入签名凭据前编译签名器。

## 标准 Cargo 布局

`Cargo.toml`、`Cargo.lock` 和应用的 `src/` 已迁到仓库根目录。共享核心与签名器位于 `crates/`，资源、打包脚本和发行配置分别位于 `assets/`、`packaging/` 和 `release.json`。从根目录运行 Cargo 默认选择 GPUI。版本、签名公钥、更新地址、SQLite 迁移及依赖锁文件与搬移前一致。

独立代码审查、根目录 `make check` 与 Actions 语法检查通过。macOS 和 Windows 打包脚本在本地用模拟打包器生成配置并核对了应用标识、图标路径及安装包名。[原生构建指南](../../native-build.md)

从根目录重新构建的 Linux 稳定二进制及 DEB、RPM、AppImage 均通过启动和 SQLite 检查。桌面回放的 Git 夹具已改用 Python，Atlas 和 Beacon 的固定提交、双语内容、变更列表、提交数及冲突索引阶段与原夹具一致。

## 精简 CI 触发

普通分支推送在 Linux、macOS、Windows 各运行一项 Clippy 和测试。fork PR 复用这三项，同库 PR 使用分支推送的结果。版本标签启动安装包、签名和发行草稿；桌面双端回放改为手动触发。正式发行发布后，从 `main` 调度 GitHub Pages 部署，并检出发布标签的站点内容。

代码审查、`make check` 和 `actionlint` 通过。模拟标签验证版本匹配并拒绝不匹配的标签。用临时密钥回放发行汇总，五份签名、八个清单条目和 13 个预期归档文件通过校验。正式标签和发布后的 Pages 部署由发行验证覆盖。

## 三平台分支检查

首轮分支检查暴露了 Windows Clippy 的 enum 大小差异，以及 Ubuntu 默认 `umask 022` 下回滚误判工作区权限的问题。回滚继续匹配文件内容和权限，Git 写入成功时补录实际权限。Linux 容器中的回归测试通过。[首轮分支 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/46837117323)

后续检查发现 macOS 和 Windows 使用私有索引生成恢复 stash 时，libgit2 对两份 diff 采用不同的大小写排序。恢复 stash 改用已挂载索引的排序规则，现有 dirty checkout 测试显式启用 `core.ignorecase`。Windows 工作区快照使用仍持有写权限的文件句柄刷盘，配置草稿关闭文件句柄后再交给 libgit2。路径和换行断言使用可移植夹具。[三平台复验](https://github.com/Yangshifu1024/GitWave/actions/runs/46839421904)

Windows 复验只剩交互式 rebase 暂停标记替换失败。保留文件身份句柄用于确认原标记，通过支持 Windows 打开句柄场景的原子重命名替换标记。回归测试覆盖替换和撤销。[Windows 复验](https://github.com/Yangshifu1024/GitWave/actions/runs/46841354240/job/143322495020)
