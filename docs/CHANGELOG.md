# 更新日志

本项目遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## v0.4.0 — 2026-12-28

### 新增

- **任务循环执行（参照 TickTick，[REQ-0015](requirements/REQ-0015-task-recurrence.md) / [ADR-0009](adr/ADR-0009-task-recurrence-model.md)）**：
  - 6 档预设：不重复 / 每天 / 每周 / 每月 / 每年 / 自定义；开启循环但未填截止日期时自动设为今天。
  - 自定义面板（任务编辑器内联展开，不弹层叠弹窗）：按到期时间 / 按完成日期、间隔 N 天/周/月/年、周几多选、
    按月按日期多选或按第 N 个 / 最后一个星期几、跳过周末顺延周一、实时规则与「下一次日期」预览卡。
  - 结束条件三态：永不结束 / 截止日期结束 / 满 N 次结束（按审阅结论，满次数模式按实际完成日 + 间隔推算下一期）。
  - 实例推进：勾选完成当期保留为已完成（含当期标签与番茄钟记录）并自动生成下一期，下一期专注从 0 重新累计；
    对过期欠账自动跳过到未来的周期日；支持「跳过本次」（不记完成直接推进）与「终止循环」。
  - 编辑循环任务有改动时弹出「取消 / 仅本次 / 所有循环」范围确认副窗口：「仅本次」只改当期、下一期自动回到系列原模板；
    「所有循环」更新整个系列模板。循环任务点行内 `✕` 弹「取消 / 跳过本次 / 终止循环」三按钮确认窗。
  - 取消完成循环期时，若下一期未被修改且无专注记录会自动撤回下一期；若已修改或有专注记录则提示不强行撤回。
  - 任务列表循环标识与用户标签分组显示：用户标签胶囊在前，调度组在后（`↻` 强调色小图标 + 灰色到期日、无胶囊底色、组间留距），
    不与标签混淆；已完成循环期支持导出（`format_version` 保持 3，含 `repeat` 快照），
    导入历史不会自动派生循环待办。数据库 `tasks` 表增量加 3 个可空列，老版本数据库自动平滑迁移。

## v0.3.0 — 2026-12-25

### 新增

- **副窗口自动并排 + 磁吸吸附**：设置窗默认根据主窗位置自动在左侧或右侧横向并排（顶边对齐、无缝贴合）；
  保留标题栏自由拖动，手动拖回主窗附近松手后会自动磁吸对齐并排；吸附状态下主窗移动副窗跟随，
  拉远即脱开恢复浮动。编辑 / 新建任务、新建 / 重命名清单、导出选项、删除任务 / 清单确认也统一改为
  这种独立吸附窗口（替代原先压在主窗上的内嵌弹窗），支持 `Esc` 关闭，主窗最小化到托盘时一并关闭
  （[REQ-0014](requirements/REQ-0014-docked-secondary-windows.md)）

- **JSON 导入**：主窗工具条「导出 JSON」旁新增「导入 JSON」。读取端按跨版本兼容规则解析：
  旧版本缺的字段自动补默认值、遇到未知字段与未来版本号直接忽略、v1 字符串标签与
  v2+ 带色标签都接受、未知优先级回落「无」；导入按任务 id 幂等，重复导入不会产生副本，
  清单按名匹配、标签按名复用，完成后 toast 汇报导入 / 跳过数量
  （[REQ-0010](requirements/REQ-0010-json-import-export-compat.md)）
- **窗口透明度**：设置 → 常规 → 窗口新增「窗口透明度」滑杆（50%–100%），
  主窗实时透出桌面并记住设置；100% 时保持完全不透明与亚像素文字渲染
  （[REQ-0011](requirements/REQ-0011-window-opacity.md)）
- **窗口位置记忆**：拖动 / 缩放后自动记住主窗位置，关闭再打开回到原位；
  启动时校验位置仍落在某块可见显示器内，否则回落居中
  （[REQ-0012](requirements/REQ-0012-window-position-persistence.md)）
- **首页标签直接删除**：快速添加选择行里的标签变为「名称 ×」，点名称仍是选中 / 取消，
  点 × 直接删除该标签（只切断关联，任务保留），筛选与选中状态一并清理
  （[REQ-0013](requirements/REQ-0013-home-tag-delete.md)）

### 修复

- **设置窗新建的孤立标签首页选不到**：设置窗新建 / 改色 / 删除标签后没有广播设置变更，
  主窗标签清单不刷新，导致没有任何任务关联的标签在选择行里看不到
  （[BUG-0011](bugs/BUG-0011-unlinked-tag-missing-in-quick-picker.md)）
- **长标签名把界面撑出视口**：任务行、筛选条、编辑器与首页选择行的标签 chip 增加最大宽度、
  可收缩与文本省略，不再超出视口宽度
  （[BUG-0012](bugs/BUG-0012-tag-chip-overflows-viewport.md)）
- **窗口位置记忆不再每次重启上移 4px**：创建主窗后按实测客户区原点平移校正，
  反复重启位置保持稳定（[BUG-0013](bugs/BUG-0013-window-position-drifts-upward.md)）
- **点「导入 / 导出 JSON」不再刷屏 `RefCell already borrowed`**：文件对话框改在后台线程弹出，
  不再重入 gpui 事件循环（[BUG-0014](bugs/BUG-0014-file-dialog-refcell-reentrancy.md)）
- **「一般工作」标签看似选不中**：它的颜色 `#6B7280` 与未选中灰完全相同，选中后看不出变化；
  现选中改为实心标签色底 + 白色加粗 + `✓` 前缀，未选中改为透明底细描边，任何颜色都能一眼区分
  （[BUG-0015](bugs/BUG-0015-quick-tag-selected-state-indistinguishable.md)）
- **任务行灰色外框不占满视口**：虚拟列表对每个子项按根节点单独布局，行根需自己声明宽度；
  任务行与分组头根节点补 `w_full()`，行框 / hover 底色横向铺满视口
  （[BUG-0016](bugs/BUG-0016-task-row-width-collapses.md)）
- **退出后托盘不再残留图标**：原先 `TrayIcon` 被放进不会自然结束的异步轮询任务里，点 `✕` 退出时
  没来得及 `Drop` 发送 `NIM_DELETE` 进程就退出了，Explorer 留到鼠标划过才清理；现改为托盘对象由
  主线程显式持有，点 `✕`、托盘菜单「退出」、`on_app_quit` 与事件循环结束时都会先同步移除托盘图标再退出；
  最小化到托盘（`—`）时图标照常保留、左键点击仍可还原主窗
  （[BUG-0017](bugs/BUG-0017-tray-icon-residue-after-exit.md)）

## v0.2.2 — 2026-12-03

### 变更

- **`✕` 现在是退出程序**，不再是隐藏到托盘。此前 ✕ 与 `—` 行为完全相同，点完窗口消失、
  进程还在、托盘图标还在，用户以为是「关不掉」。想让它留在后台继续计时请用 `—`
  （[REQ-0009](requirements/REQ-0009-close-quits-app.md)）

### 修复

- **重复启动不再产生第二个实例**：以前关闭后再双击 exe 会再起一个进程和一个托盘图标，
  旧的还藏在托盘里，关几次就堆几个图标。现在用命名互斥体保证单实例，第二次启动只把
  已有窗口叫到前台然后自己退出（[BUG-0010](bugs/BUG-0010-multiple-instances-tray-icons.md)）

## v0.2.1 — 2026-12-03

### 修复

- **发布版不再带控制台窗口**：此前 release 产物是 `CONSOLE` 子系统（PE `Subsystem = 3`），
  双击先弹一个黑框、关掉它应用也跟着退。改为非 debug 构建使用 `WINDOWS_GUI` 子系统
  （[BUG-0009](bugs/BUG-0009-console-window-in-release.md)）。debug 仍保留控制台以便看日志

## v0.2.0 — 2026-11-30

产品更名为 **Toktok**，数据层迁移到 toasty ORM，界面改用 gpui-kit 组件库重建。

### 破坏性变更

- **应用更名**：包名 `ticktick-*` → `toktok-*`，二进制 `ticktick.exe` → `toktok.exe`，AUMID 改为 `vfq.Toktok.Desktop`
- **数据目录变更**：`%APPDATA%\ticktick-lite\TickTickLite\data\` → `%APPDATA%\toktok\Toktok\data\`。v0.1.0 的数据**不自动迁移**，旧文件留在原处
- **导出格式升到 `format_version: 3`**：`app` 字段由 `ticktick-lite` 改为 `toktok`，结构不变

### 新增

- **品牌图标**：蓝色圆角方块 + 白色对勾 + 计时圆点；16/24 px 使用简化版；7 个尺寸打包进 ICO
- **exe 资源**：任务栏与资源管理器显示应用图标；属性页有 `FileDescription` 与 `FileVersion`
- **PerMonitorV2 DPI 感知**：高缩放下界面不再发虚。实际由 rustc 给 msvc 目标的内建清单提供
  （`dpiAwareness = PerMonitorV2`），自己不必嵌清单——嵌了反而会与它撞车报 `CVT1100`；
  代码里保留一次运行时兜底调用，见 [BUG-0005](bugs/BUG-0005-manifest-conflicts-with-rustc.md)

### 变更

- 数据层改由 toasty ORM 管理，不再手写任何 SQL（详见 [REQ-0004](requirements/REQ-0004-toasty-orm-migration.md)）：
  - 新增 `crates/store` 读写层，持独立 tokio runtime 与独占 `Db`；显示层经 `bridge::submit` 异步派单
  - 表结构改为 `#[derive(Model)]` 定义，迁移由 `toasty-cli` 生成并内嵌进二进制
  - 标签 OR 过滤改为两次查询（先查中间表得 id，再按 id 取任务），不再用 `EXISTS` 子查询
  - 删除清单/任务时显式清理 `task_tags` 与番茄记录（toasty 不做中间表级联）
  - `rusqlite` 不再是直接依赖
- 界面改用 `gpui-kit` 的组件库重建（详见 [REQ-0005](requirements/REQ-0005-ui-component-redesign.md)）：
  - 控件全部换成组件库实现：`Button` / `Switch` / `Checkbox` / `Tag` / `NumberInput`（数值加减）/ `Progress` / `Empty`
  - 编辑器、清单编辑、导出、删除确认改用 `Dialog` / `AlertDialog`：遮罩、居中、Esc 关闭、焦点陷阱由组件负责
  - 任务列表改为虚拟滚动，只渲染可视区内的行；行高按「有无元信息」两档定高，保证滚动偏移不漂移
  - 窗口 380×620 → **420×700**，行高 34 → 40，设置窗 440×560 → 460×600
- 新增**深浅色主题**：设置页「外观」可选跟随系统 / 浅色 / 深色，切换即时生效、无需重启；
  设置键 `ui.theme`（旧库缺该键时回落「跟随系统」）
- **任务行去掉行内优先级圆点**：它与行尾 `✎` 同处编辑热区、点击行为完全一致，信息上又与
  分组头和左侧色条重复，属三重编码。优先级改由「分组头（圆点 + 名称 + 计数）+ 行左侧色条」
  表达，标题相应左移（[REQ-0007](requirements/REQ-0007-row-priority-dot-removal.md)）
- **快速添加可直接选清单与标签**：输入框下方常驻一条选择行——「清单」单选（跟随时高亮
  当前筛选的清单）、「标签」多选，两组前面各带一个 12px 微标签，选项多了一行内自动换行。
  回车创建的任务直接带上所选，不必再建完点进去改。创建后清单保留、标签清空；切换清单
  筛选时选择回到「跟随」（[REQ-0008](requirements/REQ-0008-quick-add-picker.md)）。
  选择行**不做展开 / 收起**：那要维护 hover+focus 状态机，且 chip 可能在按键中途被摘除
  导致点击静默失效

### 修复

- **点勾选框不再弹编辑框**：勾选/取消完成只改状态，立即划线或恢复，不再连带触发
  整行的「点行进编辑」。改法是把 `on_click` 从整行收窄到标题这一段，
  让控件不在热区内——`cx.stop_propagation()` 在这个 gpui 版本挡不住祖先的
  click 监听（[BUG-0008](bugs/BUG-0008-row-click-opens-editor.md)）。同一处修掉的
  还有：点 ✕ 删除时底下压着的编辑框、点标签 chip 筛选时弹出的编辑框
- **点任务行即可进入编辑**。设计稿承诺的交互此前只有行尾的 ✎ 按钮能触发；现在点标题
  区域即打开编辑器，行内按钮与标签 chip 各走各的动作。
  实现时撞上组件库的硬性约束：`Button` 内部恒定注册 hover 样式，外面再叠
  gpui 的 `.hover()` 会 panic `hover style already set`（[BUG-0006](bugs/BUG-0006-button-hover-panic.md)）
- **设置页「主题」三选一不再被裁掉**：「深色」原本被挤出面板，外观区改为上下分层布局，
  胶囊窄屏下自动换行（[BUG-0007](bugs/BUG-0007-theme-pills-clipped.md)）
- **DPI 感知日志不再报错**：rustc 给 msvc 目标的内建清单本就声明了 PerMonitorV2，
  运行时那次调用必然返回「拒绝访问」，日志由 `warn` 降为 `info`（[BUG-0005](bugs/BUG-0005-manifest-conflicts-with-rustc.md) 补充）

## v0.1.0 — 2026-11-29

首个可发布版本。Windows-only 桌面应用，单文件 `ticktick.exe`，无需安装。

### 新增

- **桌面悬浮小窗**：380×620 无边框窗口，自绘 40px 标题栏，可拖动；「置顶」常驻最前；关闭按钮最小化到系统托盘
- **多清单（vault）**：顶部横向 chip 切换，chip 显示该清单进行中任务数，支持新建 / 重命名 / 删除
- **任务管理**：快速添加（回车即建）、优先级（高 / 中 / 低 / 无）分组显示、截止日期、备注、行内编辑
- **标签系统**：任务可带多个标签；8 色板自动派生颜色（同名同色）；任务行彩色 chip 点击即筛选；顶部筛选条可逐个移除
- **独立设置窗口**：440×560 独立 gpui 窗口，左导航「常规 / 番茄钟 / 标签」；改动即时生效并落库
- **番茄钟插件**：默认收起的浮层，从标题栏 🍅 展开；专注 / 短休 / 长休时长与轮次可配；到点弹 Windows 系统通知；可从任务行「▶」对具体任务发起专注
- **JSON 导出**：按 vault 导出全部已完成任务，含标签、时间戳、番茄钟记录与累计专注时长
- **系统托盘**：菜单「显示窗口 / 退出」，单击图标还原窗口

### 变更

- **导出格式升至 `format_version: 2`**：`tags` 由 `["字符串"]` 改为 `[{"name","color"}]`，
  颜色为 `#RRGGBB`。**这是破坏性变更**，读取 v1 导出的脚本需相应调整（v1 的 `format_version` 仍能被本版本识别）
- 设置项从零散 KV 迁到结构化键（`ui.topmost` / `ui.show_completed` / `pomodoro.*`），
  旧键 `pomodoro_focus_mins` 保留只读兼容
- 数据库 schema v1 → v2：新增 `idx_task_tags_tag_id` 索引，并为历史标签回填颜色（迁移幂等）

### 修复

- **窗口无法拖动**：`window.start_window_move()` 在 Windows 后端是空实现，改用
  `window_control_area(WindowControlArea::Drag)` 映射到 `WM_NCHITTEST → HTCAPTION`
- **清单 chip 被截断**：gpui flex 默认 `flex_shrink: 1.0` 会压缩 chip，改为显式 `flex_shrink_0()`
  并对文本启用 `truncate()`

### 已知限制

- 仅支持 Windows 10/11；macOS / Linux 未验证
- 系统通知依赖 `HKCU\SOFTWARE\Classes\AppUserModelId\vfq.TickTickLite.Desktop` 注册，
  首次运行自动写入；若被安全软件拦截，通知会退化为应用内提示
- 无自动更新，升级需手动替换 exe
- 番茄钟计时不跨进程持久化：应用退出后未完成的专注不恢复

### 校验

- 数据文件：`%APPDATA%\ticktick-lite\TickTickLite\data\data.db`（SQLite WAL，与 `-wal` / `-shm` 一同备份）
