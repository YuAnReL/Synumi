# 工作流启动器、交互式输入与截图开发文档

开发分三步。先让已固化工作流通过全局列表启动，再接入交互式 Input，最后接入截图和标注。以下条目是实施计划和验收条件。 [产品设计](2026-12-12-workflow-launcher-and-screenshot-design.md)

## 1. 全局快捷键和工作流列表

实现与验证见 [第一阶段记录](2026-12-12-workflow-launcher-first-stage.md)。

1. **区分列表快捷键与直达快捷键。** 在本机设置保存列表快捷键，宿主统一注册、分发及报告冲突。工作流记录仍能加载现有直达键，并支持只从列表启动的记录。列表使用已固化工作流的顺序，单个直达键未设置或注册失败的工作流仍可从列表启动。更改快捷键注册失败时保留原配置及有效的注册。 [设置存储](../frontend/src-tauri/src/settings.rs) · [全局快捷键分发](../frontend/src-tauri/src/host.rs) · [工作流存储](../frontend/src-tauri/src/workflows.rs)
2. **在列表激活前取得焦点快照。** 宿主收到快捷键时记录新会话 ID、原窗口、焦点代次、剪贴板版本和复制年龄，并固定本次候选的工作流修订。只有候选工作流需要焦点数据时才调用连接器。用一次原控件读取派生「当前输入框」和「选中文本」两种结果，并给慢读取设置截止时间。原应用提前失焦时让依赖该读取的工作流得到具体原因。列表取得焦点后沿用已有快照。 [焦点范围处理](../frontend/src-tauri/src/input/mod.rs) · [Input 取数](../frontend/src-tauri/src/workflows/acquisition.rs)
3. **拆开取数、选择和运行。** 版本 3 至 4 通过兼容层按原有规则预检，版本 5 使用现有脚本化 Input。剪贴板和文件由请求它们的脚本触发读取，结果按入口 ID、修订和模态在本次会话内复用。并发及暂存占用由宿主限制。剪贴板在首次读取前已变更时返回来源变化，条件允许时脚本可以继续回退。列表接收行状态和诊断摘要，检查完成后按「已匹配输入」「打开输入框」「未匹配输入」顺序归组，组内用工作流库顺序。键盘定位使用工作流 ID。 [Input 执行和诊断类型](../backend/src/modules/workflow/acquisition.rs)
4. **单次接受选择并交给现有执行链。** 宿主验证会话、工作流 ID、修订及行状态，再接受一次有效的运行选择。灰色行的操作只读取诊断。取消、窗口失效、关闭或新会话使旧请求失效，迟到的结果不能更新较新的列表。把选中项的输入复制或移入正式工作区。当前 `start_with_workspace` 会移动传入目录，多个候选共用的缓存目录需要在交接时与正式工作区隔开。选中项才创建正式运行并调用下游，结果沿用 `run_workflow_input` 的交付与 Apply 校验。 [工作区和历史运行](../frontend/src-tauri/src/workflows.rs) · [Review gate](../frontend/src-tauri/src/review.rs)

## 2. 交互式 Input、表单与 Agent

实现与验证见 [交互式工作流输入](2026-12-12-workflow-interactive-input.md)。

| 组件 | 实施内容 |
| --- | --- |
| 图定义、固化与打包 | 给 Input 增加明确的交互式变体。工作版本计划使用版本 6，为希望在选中后提供输入的工作流声明字段、提示、必填性、获取方式和可选的提交校验脚本。校验保持单一 Input 节点、现有模态约束和共享的视觉字段。已发布的版本 3 至 5 继续通过兼容路径读取。 |
| 列表窗口与表单 | 交互式项进入第二组。列表选择或直达键创建表单会话。首批控件为文本输入、图片粘贴或选择文件，以及音频文件。图片截图按钮在第三阶段接入。字段由受控的 WebView 控件渲染，打开系统文件选择器或截图编辑器后返回同一表单。 |
| 提交与结果 | 界面可以提示缺少必填项，宿主在提交时重新校验字段、内容格式、大小限制和工作流修订。提交校验失败时保留已填字段。校验脚本在提交后通过受限接口读取表单数据，并沿用 Input 的失败条件结构。提交成功后将标准 `Data` 交给现有执行器。表单来源可以显示或复制结果。 |
| Agent 和 Skill | Agent 根据需求生成启动方式和表单字段，同时保留可编程取数工作流的现有编写契约。更新应用内 Agent、仓库 Skill 参考、打包器和示例，并用实际包验证新旧格式导入和导出。包内保存声明及脚本。本机直达键、绑定路径、表单数据和截图按本机会话处理。 |

前端新增的窗口、脚本和样式应加入 Tauri 资源清单。列表与表单各自使用最小 IPC 能力，宿主校验窗口、会话和工作流修订。列表的 IPC 返回状态、稳定 ID 和诊断摘要。表单提交与截图回填沿用会话内附件引用。原焦点快照保留在宿主。 [图定义](../backend/src/modules/workflow/definition.rs) · [归档格式](../backend/src/modules/workflow/bundle.rs) · [Agent 指令](../backend/src/modules/workflow/author.rs) · [Skill 格式参考](../skills/synumi-workflow/references/workflow-format.md) · [Tauri 资源清单](../frontend/src-tauri/tauri.conf.json)

## 3. 截图、标注和图片交付

实现与验证见 [截图、标注和图片交付](2026-12-13-workflow-screenshot-implementation.md)。

1. 接入「数据入口 → 图片」与表单图片字段的截图按钮。两处共用一个截图会话，只有用户点按钮才进入选区和权限流程。按设计中的平台方案实现单显示器选区捕获。在确认后移除或排除遮罩和相关窗口，并将选区从界面坐标映射到对应显示器的原图像素。获得有效帧后结束捕获，将裁切结果交给编辑器。 [Windows 原生连接层](../frontend/platforms/windows/) · [macOS 原生连接层](../frontend/platforms/macos/) · [平台方案](2026-12-12-workflow-launcher-and-screenshot-design.md#截图和标注)
2. 用共享 WebView 编辑器显示图像。裁剪、自由画笔、箭头、矩形和撤销以图片像素坐标记录，缩放只影响预览。交付统一导出合成后的 PNG，并检查实际尺寸、类型和字节数。取消或重新截图时释放被替换的临时图像。
3. 复制和保存交给宿主调用系统接口。复制成功后按平台剪贴板版本记录一笔用户触发的图片复制，使既有的 15 秒规则可使用该图。保留现有建议结果复制的来源标记。保存调用系统保存对话框。「使用此图」只更新发起请求的表单会话，随后仍需要用户提交运行。 [Windows 剪贴板](../frontend/src-tauri/src/input/clipboard.rs) · [macOS 剪贴板](../frontend/src-tauri/src/input/macos_clipboard.rs) · [图片入口分类](2026-12-12-input-acquisition-categories.md)

## 验收安排

| 场景 | 通过条件 |
| --- | --- |
| 三组排序和键盘交互 | 同时准备能读到选区、无需预检、缺少图片的三个工作流，验证顺序和灰色行诊断。匹配状态更新期间，回车作用于焦点所在工作流。 |
| 列表预检的副作用 | 打开列表或查看未匹配原因后，模型调用计数、写回计数和正式运行数均为零。点击已匹配项两次只产生一次运行。 |
| 焦点和剪贴板变化 | 列表打开后仍使用触发时的原选区。读取前剪贴板版本变化时返回实际原因或按脚本回退。切换应用、关闭、超时后，旧会话的晚到结果失效。 |
| 表单提交 | 无选区和剪贴板内容时仍能打开交互式表单。缺必填项或附件类型错误时保留表单内容。有效提交后只运行一次，取消时释放会话附件。 |
| 直达键和写回 | 旧直达键继续启动原工作流，新直达键可打开交互式表单。快捷键冲突可恢复。焦点写回仍需用户点 Apply，原稿变化时拒绝写回。 |
| 截图及跨平台交付 | Windows 和 macOS 实机覆盖系统授权、拒绝及取消、混合缩放和标注导出。复制后验证第三方编辑器收得到图片，并验证 15 秒内进入已匹配组、超时后按脚本回退。表单截图回填后通过正常提交完成运行。 |
| 包和 Agent | 用合成样本验证 Agent 能生成两种启动方式。回归版本 3 至 5，加上表单工作流的打包、导入、固化及重开验证。 |

实现后在仓库根目录运行以下自动化检查。连接器测试在对应平台执行。

```text
cargo test --manifest-path backend/Cargo.toml
cargo test --locked --manifest-path frontend/src-tauri/Cargo.toml
cargo test --manifest-path frontend/platforms/windows/Cargo.toml
cargo test --manifest-path frontend/platforms/macos/Cargo.toml
node --test frontend/test/bridge.test.cjs frontend/test/tray.test.cjs frontend/test/workflow-graph.test.mjs frontend/test/mock-provider.test.cjs
python -m unittest discover -s skills/synumi-workflow/scripts -p test_package_workflow.py
```

随后进行 Windows 锁定构建、嵌入式 WebView2 检查，以及 Windows 和 macOS 的快捷键、截图与写回实测。测试使用合成内容、隔离配置和本地模拟模型。 [Windows 验证指南](../frontend/README.md#build-and-package) · [macOS 验证指南](../frontend/README.macos.md#build-and-package)
