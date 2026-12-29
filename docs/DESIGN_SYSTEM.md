# DuskTavern 视觉与交互设计规范（Dusklight Glass）

本文档定义 **Dusklight Glass（暮光玻璃）** 设计系统的色彩体系、形态几何、排版阶梯、毛玻璃材质参数、移动端高刷性能护栏以及跨端响应式布局规范。所有 Flutter UI 组件开发必须严格引用本规范定义的 Design Token，禁止在业务页面散落硬编码色值与临时圆角。

---

## 1. 设计理念

**Dusklight Glass** 将静谧深邃的暮光青绿调与克制的液态毛玻璃层次结合，兼顾长时间沉浸式阅读的舒适度与原生应用的精致触感：
- **克制的材质深度**：用微带青绿调的多级表面构建清晰纵深，仅在导航 chrome 与浮层使用高斯模糊毛玻璃，正文阅读区保持高对比度、低视觉噪音。
- **有机平滑的形态**：全应用放弃生硬的普通圆角，统一采用连续曲率圆角（Squircle）与胶囊形（Pill）操作件。
- **移动端高刷优先**：美观绝不以牺牲掉帧为代价，所有玻璃效果从第一天起内置性能预算与可切换降级档位。

---

## 2. 色彩系统（Dusklight — Hue `170`）

全应用围绕青绿暮光色相（`H ≈ 170°`）建立完整的 **深色模式（默认）** 与 **浅色模式** 双主题 Token。

### 2.1 深色模式 Token（Dark Default）

| Token 名称 | 色值 | 用途说明 |
| :--- | :--- | :--- |
| `brand.primary` | `#13C097` | 主强调色：主按钮、发送按钮、选中态指示、活跃光标 |
| `brand.primaryHover` | `#1ED4A9` | 桌面端悬停 / 高亮反馈态 |
| `brand.primaryDeep` | `#0E9474` | 按压态、深色渐变收尾 |
| `brand.secondary` | `#5AD6BC` | 次强调色：柔和青绿徽章、二级图标、辅助高亮 |
| `brand.tintSubtle` | `rgba(19, 192, 151, 0.14)` | 选中行底色、激活标签背景、用户气泡微弱染色 |
| `surface.canvas` | `#050B08` | 最底层应用画布背景 |
| `surface.base` | `#0A1410` | 主内容区底面（侧栏、对话主舞台） |
| `surface.elevated1` | `#101E19` | 普通卡片、角色气泡背景、输入框底面 |
| `surface.elevated2` | `#162922` | 悬停态卡片、用户气泡底面、次级分组面板 |
| `surface.elevated3` | `#1E362D` | 弹出菜单实色兜底、高权重强调卡片 |
| `glass.fill` | `rgba(16, 30, 25, 0.68)` | 标准毛玻璃容器半透明填充（配合模糊层） |
| `glass.fillHeavy` | `rgba(10, 20, 16, 0.78)` | 抽屉 / 弹窗高遮蔽毛玻璃填充 |
| `glass.topHighlight` | `rgba(210, 255, 244, 0.14)` | 玻璃容器顶部 `0.5px` 内高光描边 |
| `border.subtle` | `rgba(165, 214, 198, 0.10)` | 分隔线、静态卡片细描边 |
| `border.strong` | `rgba(165, 214, 198, 0.22)` | 聚焦态边框、交互控件外框 |
| `text.primary` | `#EAF6F1` | 正文、标题、核心可读内容（最差底面 `elevated3` 11.69:1；`base` 16.91:1 / `canvas` 17.91:1） |
| `text.secondary` | `#A4BEB5` | 副标题、时间戳、辅助说明（最差底面 `elevated3` 6.55:1；`base` 9.47:1） |
| `text.muted` | `#85A097` | 占位符、禁用文案、次级元数据（最差底面 `elevated3` 4.61:1；`elevated1` 6.12:1 / `base` 6.67:1） |
| `text.onPrimary` | `#041510` | 位于 `#13C097` 主按钮上的文字与图标（8.05:1） |

### 2.2 浅色模式 Token（Light Default）

| Token 名称 | 色值 | 用途说明 |
| :--- | :--- | :--- |
| `brand.primary` | `#007E58` | 主强调色：主按钮、发送按钮、选中态（配 `#FFFFFF` 5.09:1；配 `base` 4.79:1 / `canvas` 4.56:1） |
| `brand.primaryHover` | `#00724F` | 桌面端悬停 / 高亮反馈态（配 `#FFFFFF` 5.97:1；配 `canvas` 5.35:1） |
| `brand.primaryDeep` | `#00694B` | 深强调色：按压态、链接文字、高对比度图标（配 `#FFFFFF` 6.73:1；配 `canvas` 6.03:1） |
| `brand.secondary` | `#147B5E` | 次强调色：柔和青绿装饰与辅助标签（配白底 5.22:1；配 `base` 4.91:1 / `canvas` 4.68:1） |
| `brand.tintSubtle` | `rgba(0, 126, 88, 0.10)` | 选中态底色、标签浅底 |
| `surface.canvas` | `#EAF5F0` | 最底层应用画布背景 |
| `surface.base` | `#F2FAF6` | 主阅读区域与侧栏底面 |
| `surface.elevated1` | `#FFFFFF` | 卡片、角色消息气泡、设置分组底面 |
| `surface.elevated2` | `#E1F0E9` | 输入区底面、用户消息气泡、次级面板 |
| `surface.elevated3` | `#D5E9E0` | 强分组头部、选中态实体卡片 |
| `glass.fill` | `rgba(242, 250, 246, 0.72)` | 标准毛玻璃半透明填充 |
| `glass.fillHeavy` | `rgba(255, 255, 255, 0.82)` | 弹窗 / 底部抽屉毛玻璃填充 |
| `glass.topHighlight` | `rgba(255, 255, 255, 0.85)` | 玻璃容器顶部 `0.5px` 内高光描边 |
| `border.subtle` | `rgba(11, 20, 17, 0.08)` | 常规分割线与描边 |
| `border.strong` | `rgba(11, 20, 17, 0.16)` | 聚焦边框与按钮描边 |
| `text.primary` | `#0B1411` | 主文字、正文、标题（最差底面 `elevated3` 14.76:1；`canvas` 16.77:1 / `elevated1` 18.71:1） |
| `text.secondary` | `#3D564E` | 副标题、时间戳、辅助文案（最差底面 `elevated3` 6.27:1；`canvas` 7.13:1 / `elevated1` 7.96:1） |
| `text.muted` | `#516961` | 占位符、禁用文案、次级元数据（最差底面 `elevated3` 4.67:1；`canvas` 5.31:1 / `elevated1` 5.93:1） |
| `text.onPrimary` | `#FFFFFF` | 位于 `#007E58` 主按钮上的文字与图标（5.09:1） |

### 2.3 语义状态色（双模式协调）

| 语义角色 | 深色模式前景色 / 底色 | 浅色模式前景色 / 底色 | 典型场景 |
| :--- | :--- | :--- | :--- |
| `semantic.success` | `#34D399` / `rgba(52, 211, 153, 0.14)` | `#046C4B` / `rgba(4, 108, 75, 0.10)` | 同步完成、导入校验通过 |
| `semantic.warning` | `#FBBF24` / `rgba(251, 191, 36, 0.14)` | `#A14A07` / `rgba(161, 74, 7, 0.10)` | 同步冲突提醒、接近 Token 上限 |
| `semantic.danger` | `#F87171` / `rgba(248, 113, 113, 0.15)` | `#C81E1E` / `rgba(200, 30, 30, 0.10)` | 删除确认、API 鉴权失败、错误提示 |
| `semantic.info` | `#38BDF8` / `rgba(56, 189, 248, 0.14)` | `#0369A1` / `rgba(3, 105, 161, 0.10)` | 世界书命中提示、流式生成状态 |

### 2.4 WCAG 2.1 AA 对比度核验基线（普通文字 >= 4.5:1）

以下为按 WCAG 2.1 相对亮度公式实测的关键前背景配对（含最差层级底面 `elevated3` 与浅色语义 10% tint 合成底面）：

| 模式与配对 | 前景 / 背景 | 实测对比度 | 判定 |
| :--- | :--- | :---: | :---: |
| 深色 `text.primary` / `elevated3`（最差底面） | `#EAF6F1` / `#1E362D` | `11.69:1` | ✅ AA/AAA |
| 深色 `text.secondary` / `elevated3`（最差底面） | `#A4BEB5` / `#1E362D` | `6.55:1` | ✅ AA |
| 深色 `text.muted` / `elevated3`（最差底面） | `#85A097` / `#1E362D` | `4.61:1` | ✅ AA |
| 深色 `text.onPrimary` / `brand.primary` | `#041510` / `#13C097` | `8.05:1` | ✅ AA/AAA |
| 深色 `semantic.danger` / `elevated3`（四语义最严） | `#F87171` / `#1E362D` | `4.68:1` | ✅ AA |
| 浅色 `text.primary` / `elevated3`（最差底面） | `#0B1411` / `#D5E9E0` | `14.76:1` | ✅ AA/AAA |
| 浅色 `text.secondary` / `elevated3`（最差底面） | `#3D564E` / `#D5E9E0` | `6.27:1` | ✅ AA |
| 浅色 `text.muted` / `elevated3`（最差底面） | `#516961` / `#D5E9E0` | `4.67:1` | ✅ AA |
| 浅色 `text.onPrimary` / `brand.primary` | `#FFFFFF` / `#007E58` | `5.09:1` | ✅ AA |
| 浅色 `text.onPrimary` / `brand.primaryHover` | `#FFFFFF` / `#00724F` | `5.97:1` | ✅ AA |
| 浅色 `brand.secondary` / `elevated1`（白底） | `#147B5E` / `#FFFFFF` | `5.22:1` | ✅ AA |
| 浅色 `semantic.success` / `base`（及 10% tint） | `#046C4B` / `#F2FAF6` | `6.08:1` (`5.26:1`) | ✅ AA |
| 浅色 `semantic.warning` / `base`（及 10% tint） | `#A14A07` / `#F2FAF6` | `5.65:1` (`4.89:1`) | ✅ AA |
| 浅色 `semantic.danger` / `base`（及 10% tint） | `#C81E1E` / `#F2FAF6` | `5.40:1` (`4.59:1`) | ✅ AA |
| 浅色 `semantic.info` / `base`（及 10% tint） | `#0369A1` / `#F2FAF6` | `5.59:1` (`4.86:1`) | ✅ AA |

---

## 3. 形态、圆角与间距阶梯

### 3.1 平滑连续圆角（Squircle）
Flutter 中统一通过自定义封装组件基于 `ContinuousRectangleBorder` 实现（注意：Flutter `ContinuousRectangleBorder` 的 `borderRadius` 视觉等效半径约为 `RoundedRectangleBorder` 的 2.2~2.4 倍，因此设计系统封装 `DuskRadius.squircle(double visualRadius)` 统一换算，保证视觉曲率严格一致）：

| 档位 Token | 视觉半径 | 适用组件 |
| :--- | :--- | :--- |
| `radius.sm` | `12px` | 标签 Chip、紧凑输入框、代码块容器、小型图标按钮、状态徽章 |
| `radius.md` | `18px` | 消息气泡、角色列表卡片、下拉菜单、设置列表分组卡片 |
| `radius.lg` | `24px` | 模态对话框、悬浮工具面板、世界书编辑器卡片、详情抽屉卡片 |
| `radius.xl` | `28px` | 移动端底部弹出 Sheet 顶角、角色大图 Hero 卡片、欢迎引导卡片 |
| `radius.pill` | `9999px` | 底部悬浮胶囊导航栏、对话输入胶囊操作按钮、分段切换器（Segmented Pill） |

### 3.2 间距网格（4px 基准）
`space.1 = 4px`、`space.2 = 8px`、`space.3 = 12px`、`space.4 = 16px`、`space.5 = 20px`、`space.6 = 24px`、`space.8 = 32px`。
- 移动端页面左右安全留白：`16px`。
- 卡片内部标准留白：`14px–16px`。
- 对话流相邻消息间距：同角色连续消息 `6px`，跨角色切换 `14px`。

---

## 4. 排版系统

- **正文字体族**：`system-ui` 无衬线栈（Android 默认 Roboto / Noto Sans CJK，Windows 默认 Segoe UI / Microsoft YaHei UI，Linux 默认系统无衬线字体），保证零首包字体体积负担与原生清晰度。
- **等宽字体族**：`SFMono-Regular` 风格栈（`SFMono-Regular`, `JetBrains Mono`, `Cascadia Code`, `Roboto Mono`, `monospace`），专用于 Markdown 代码块、宏语法 `{{...}}`、正则表达式、Token 计数与 JSON 原始视图。

| 字阶 Token | 字号 / 行高 | 字重 | 典型用途 |
| :--- | :--- | :--- | :--- |
| `type.display` | `24px / 32px` | `600` | 页面主标题、角色详情名 |
| `type.title` | `18px / 26px` | `600` | 顶栏标题、弹窗标题、分组大标题 |
| `type.subtitle` | `15px / 22px` | `600` | 卡片标题、设置项名称、角色名 |
| `type.body` | `15px / 24px` | `400` | 角色扮演对话正文（支持用户 0.85x–1.35x 独立字号缩放） |
| `type.bodyCompact` | `14px / 20px` | `400` | 列表摘要、说明文字、世界书条目预览 |
| `type.caption` | `12px / 16px` | `500` | 时间戳、Swipe 序号（`2 / 5`）、次级标签 |
| `type.mono` | `13px / 20px` | `400` | 代码块、宏变量、正则规则、Token 统计（开启 `tabularFigures` 等宽数字） |

---

## 5. 高斯模糊毛玻璃（Frosted Glass）规范与性能护栏

### 5.1 玻璃材质层级（`DuskGlassSurface`）
所有毛玻璃效果必须统一经由 `DuskGlassSurface` 组件渲染，包含 4 个视觉要素：
1. **高斯模糊**：`ImageFilter.blur(sigmaX: r, sigmaY: r)`，半径随 §5.2 视觉材质档位分级：**完整模式（`full`）`8px–20px`**、**均衡模式（`balanced`）`6px–12px`**、**低开销模式（`lowOverhead`）彻底跳过 `BackdropFilter`**。
2. **轻度饱和度提升**：在支持的高质量模式下，叠加约 `1.15x` 饱和度滤镜矩阵，避免深色背景模糊后发灰发脏。
3. **顶部 `0.5px` 内高光描边**：容器顶部边缘绘制 `0.5px` 的 `glass.topHighlight` 亮线，配合四边 `border.subtle` 细描边，模拟真实玻璃折光倒角。
4. **柔和环境阴影**：深色模式采用低透明度扩散阴影（`rgba(0, 0, 0, 0.36)`, blur `20px`, offset `y: 8px`）；浅色模式采用极轻青灰阴影（`rgba(5, 28, 20, 0.08)`, blur `18px`, offset `y: 6px`）。

| 材质档位 | `full` 模糊半径 (`sigma`) | `balanced` 模糊半径 (`sigma`) | 典型应用容器 |
| :--- | :---: | :---: | :--- |
| `GlassTier.none` | `0px`（禁用模糊） | `0px`（禁用模糊） | **所有长列表消息气泡**、角色库网格项、普通表单项 |
| `GlassTier.subtle` | `8px` | `6px` | 悬浮小徽章（Token 浮窗、跳转到底部胶囊按钮） |
| `GlassTier.standard` | `14px` | `9px` | 顶部导航栏、底部对话输入坞、悬浮胶囊导航栏、设置浮层卡片 |
| `GlassTier.heavy` | `20px` | `12px` | 底部弹出抽屉（Bottom Sheet）、侧边抽屉、全局弹窗、状态面板 |

### 5.2 移动端性能护栏（强制执行）
为保证 Android 中端机在 90Hz / 120Hz 高刷屏下长对话滑动不掉帧、不发烫，必须严格遵守以下 4 条工程红线：

1. **严禁对消息气泡逐条套 `BackdropFilter`**：对话列表（`ListView` / `CustomScrollView`）中的每条消息仅使用 `surface.elevated1` / `surface.elevated2` 配合 `ContinuousRectangleBorder` 与 `border.subtle` 描边，绝不允许在可滚动 Item 内嵌套模糊滤镜。
2. **固定容器与并发上限**：模糊层只挂载在屏幕固定 chrome 与顶层浮层上，**同一帧内活跃的 `BackdropFilter` 节点数量上限为 3 个**（如：顶栏 + 底栏 + 1 个浮层）。
3. **重绘隔离**：所有 `DuskGlassSurface` 必须包裹精确裁剪路径（`ClipPath`）与 `RepaintBoundary`，防止模糊计算向上扩散导致整屏重绘。
4. **设置内 3 档画质降级开关**（`Appearance -> Glass Quality`）：
   - **`full`（完整暮光玻璃）**：启用标准 `8px–20px` 高斯模糊 + 轻度饱和度提升 + 内高光描边（桌面端与旗舰安卓默认）。
   - **`balanced`（均衡模式）**：模糊半径按档位缩减至 `6px–12px`（`subtle 6px / standard 9px / heavy 12px`），关闭饱和度矩阵滤镜，保留内高光与阴影。
   - **`lowOverhead`（低开销 / 关闭动态模糊）**：**完全跳过 `BackdropFilter` Widget 节点**，降级为高不透明度微透色底面（深色 `rgba(14, 27, 22, 0.94)` / 浅色 `rgba(246, 252, 249, 0.95)`）+ 清晰的 `0.5px` 顶部高光描边与柔和阴影。同时响应系统「减弱透明度 / 减弱动态效果」无障碍设置时自动回退至该档位。

---

## 6. 跨端响应式布局规范

基于窗口逻辑宽度（`MediaQuery.sizeOf(context).width`）划分为 3 个断点，共享同一套功能页面与状态层：

| 断点 | 宽度范围 | 导航骨架 | 对话舞台布局 | 辅助面板（世界书 / Prompt / Token 检查器） |
| :--- | :--- | :--- | :--- | :--- |
| **Mobile（默认优先）** | `< 600dp` | 底部悬浮胶囊导航栏（角色 / 对话 / 世界书 / 设置） | 单栏全屏沉浸式阅读；顶栏与底部输入坞采用 `GlassTier.standard` 悬浮叠层 | 手势右滑或点击顶栏胶囊弹出 `GlassTier.heavy` 底部 Sheet / 侧边抽屉 |
| **Tablet** | `600dp – 1023dp` | 左侧可折叠胶囊导航轨（Navigation Rail, `76dp`） | 左侧会话抽屉 + 主对话舞台 | 点击展开右侧覆盖式玻璃抽屉（`340dp`） |
| **Desktop** | `>= 1024dp` | 左侧固定导航轨（`72dp`） | 三栏工作台：导航轨 + 角色/历史侧栏（`280dp` 可调宽）+ 居中限宽阅读舞台（正文最大宽 `760dp`） | 右侧可常驻折叠检查器（`320dp`）：实时查看命中世界书、Token 分布、同步状态 |

### 6.1 移动端核心交互细节
- **键盘联动**：Android 软键盘弹出时，底部玻璃输入坞贴合 IME 顶部平滑上移，自动隐藏底部胶囊导航栏，最大化对话可视面积。
- **Swipe 与分支操作**：AI 消息气泡底部提供紧凑胶囊操作条（`< 2 / 4 >` 切换候选回复、重新生成、编辑、从此分支），无需多层二级菜单。
- **单手可达性**：高频操作（发送、中断生成、切换人设、快速触发世界书、新建对话）优先排布在屏幕下半区。

---

## 7. 动效与无障碍基线

- **物理弹簧曲线**：抽屉展开、胶囊切换、气泡入场采用可随时打断的弹簧/减速曲线（标准时长 `220ms–320ms`），杜绝拖沓的线性延迟。
- **Reduced Motion**：当检测到 `MediaQuery.disableAnimations == true` 时，所有位移动画收敛为轻量淡入淡出（`<= 120ms`）。
- **对比度与触控目标**：正文与次级文字均满足 WCAG AA 标准；移动端所有可点击图标/胶囊热区不小于 `44dp × 44dp`。

---

## 8. v0.2.0 视觉与交互扩展

- **动态取色与种子配色（`DuskPalette`）**：保留默认暮光青（`hue: 170`），新增系统动态取色（`dynamic_color`）及 8 组预设种子色自定义主题，通过 `DuskPalette.ensureContrast` 强制保障正文与背景 WCAG 2.1 AA（≥ 4.5:1）对比度。
- **可调玻璃材质（毛玻璃 / 仿 iOS 液态玻璃）**：通过 `DuskGlassScope` 全局分发风格、通透度与折射参数；普通设置页提供单一「通透度」滑块同步联动底色浓度与高斯模糊（`0%` 磨砂强模糊 ↔ `100%` 清透低模糊，默认 `80%`，严格受 `full: 8–20px` / `balanced: 6–12px` 护栏约束）；全局折射强度（默认 `55%`）归口「开发者选项」实时调优；Impeller 环境使用自研解析 SDF 片元着色器（`app/shaders/dusk_liquid_glass.frag`），按压水滴采用零模糊纯折射凸透镜，Skia 或均衡档位回退为 `FakeLiquid` 高光边缘绘制；低开销档位彻底跳过 `BackdropFilter`。
- **排版细调与动作/言语分色**：支持气泡/扁平布局、阅读宽度、字号、UI 缩放、行距/字距、系统字体扫描与手动导入 TTF/OTF/TTC（`local/fonts/`）；支持通过 `DialogueQuoteSyntax` 独立着色叙述、动作（`*...*`）、引号言语与思考过程，且严格零逐气泡 `BackdropFilter`。
- **动效分级与侧滑返回手势**：`DuskMotion` 统一完整/精简/关闭三级动效（尊重系统 `disableAnimations`）；支持边缘（24dp）与宽区（40%）侧滑返回并兼容 `PopScope` 与 Android 预测性返回；角色库前 12 张卡片支持轻量化交错入场（`flutter_animate`）。
- **原创 SVG 双图标体系**：`app/assets/branding/` 提供深色/浅色/单色矢量标识；Android 提供 Adaptive Icon 与 API 33 单色图层及 `activity-alias` 手动切换；桌面与旧版 Android 图标由开发期脚本 `scripts/gen_icons.mjs` 渲染生成。
- **全站顶/底栏分层与视觉一体感规范**：
  - **一级 4 主 Tab**（角色 / 对话 / 世界书 / 设置）：采用沉浸式大标题头部 + 移动端底部悬浮液态玻璃导航栏；开启壁纸时由 `DuskBackgroundCanvas` 自动叠加顶部柔和渐变保护遮罩（Top Scrim），确保状态栏与页面副标题清晰不发灰。
  - **二级 / 三级内容子页**：移动端自动隐藏底部悬浮导航栏（平板/桌面端保留左侧导航轨），并统一采用吸顶悬浮玻璃顶栏 `DuskFloatingTopBar` / `DuskSubPageScaffold`（关于页等沉浸 Hero 页使用左上角圆形悬浮玻璃返回胶囊 `DuskFloatingIconButton`），确保同屏活跃 `BackdropFilter` 严格 `<= 1`（打开弹层时 `<= 2`）。
  - **零模糊霜玻卡片、防折回超椭圆与分组设置列表**：`DuskRadius.squircle` 统一返回几何安全超椭圆 `DuskSquircleBorder`（按渲染尺寸自动钳制角半径，杜绝单行短卡片出现左右竖直折回描边）；开启壁纸时，普通列表 `SquircleCard` 默认不透明度设为 `78%` 并叠加同源高光细边与轻环境阴影（严格零 `BackdropFilter`）；设置与外观中心统一使用 `DuskGroupedCard`（外置分组标题 + 单一大圆角卡片 + 极浅缩进分割线 + 扁平 `DuskNavTile`），杜绝卡片套娃。
  - **四段式纯净对话舞台与双层玻璃输入坞**：
    - 每条消息解耦为「外部圆形头像与时间戳头部 → 独立深度思考折叠卡片（仅 AI 有思考内容时） → 纯净正文气泡（仅含正文与微底色行内代码，零 `BackdropFilter`）→ 外部极简操作行（左排轻量图标 + 右对齐 Token 统计；用户右对齐；高危删除收入 `⋯` 菜单）」，气泡永不被工具条撑重。
    - 对话舞台采用沉浸式全屏穿透滚动（顶/底悬浮玻璃栏叠加在消息列表上下两端，严格保持同屏 `BackdropFilter <= 2`）；底部输入坞采用双层玻璃卡片（上层全宽多行输入框、下层左侧思考档位与作者注释快捷图标、右侧发送/中止按钮）；长对话（≥ 4 条消息）滚动时右侧自动淡入 4 颗零模糊快速跳转按钮，静止 2 秒后淡出。
  - **全站统一悬浮玻璃弹出菜单（`DuskPopupMenuButton`）**：替代原生 Material `PopupMenuButton`，基于 `DuskGlassSurface(GlassTier.heavy)` + 语义前导图标 + 按钮下方精确定位（不遮挡顶栏标题），弹出前主动释放输入焦点并阻断关闭遮罩时的软键盘回弹；同时在 `DuskTheme` 配置全局 `popupMenuTheme` 兜底。

---

## 9. 用户界面文案与产品语言规范

对齐 `AGENTS.md §7`，普通用户可见界面的文案必须遵守以下基线（仅「开发者选项」「变更日志」与「关于 → 致谢与开源技术」为例外区）：

1. **零开发单位**：禁止展示 `px`、`dp`、`sp`、`ms`、`Hz`、`IOR`、`4.5:1` 等技术度量单位；改用百分比（`0%–100%`）、字号（`15 号`）、倍数（`1.6 倍`）或直观中文档位（`较窄 / 标准 / 较宽`、`仅屏幕边缘 / 更宽滑区`）。
2. **零底层黑话**：禁止展示 `Impeller`、`Skia`、`BackdropFilter`、`shader`、`SQLite`、`VACUUM`、`SHA256`、`G2`、`共享轴转场`、`冷启动`、`docs/...` 等开发词汇，全部改写为面向用户可感知效果的简洁自然语言。
3. **静默回退与友好报错**：底层图形/系统增强能力不可用时须自动静默回退并留档日志，禁止在普通设置页输出渲染引擎状态或加载错误；所有面向用户的错误提示均须经 `formatUserFriendlyError` 转换为易懂说明与操作建议，原始异常仅记入日志留档。

