# 工作流启动器、交互式输入与截图

实现顺序、代码位置和验收用例见 [开发文档](2026-12-12-workflow-launcher-and-screenshot-development.md)。

## 按全局快捷键选择工作流

按「打开工作流列表」快捷键，在原应用上方打开一个可用鼠标和键盘操作的列表。列表读取本机已固化的工作流，按当次取数状态分组，组内保持工作流库的顺序。

| 顺序 | 行状态 | 点击或回车 |
| --- | --- | --- |
| 1 | **已匹配输入**。工作流能用快捷键触发时取得的数据启动。 | 执行选中的工作流。先显示运行进度，再用现有结果或审阅界面呈现输出。 |
| 2 | **打开输入框**。工作流在用户选中后收集数据，所以默认可选。 | 打开该工作流的输入框。用户填好或选好数据后点「运行」，再显示结果。 |
| 3 | **未匹配输入**。所需数据缺失、条件未满足或取数遇到故障。 | 行置灰，保留「查看原因」交互。点击展开说明，工作流保持未启动。 |

灰色行显示一条简短原因，例如「缺少图片」。展开后按模态列出失败条件和实际情况，例如「最近一次复制在 28 秒前」「绑定文件无法读取」。如果数据齐全但条件未满足，就显示条件本身。权限、绑定、脚本错误和超时各用对应说明。原因来自现有 Input 的 `no_match` 和 `error` 契约。检查中的行显示「正在匹配」，完成后再归组。焦点按工作流 ID 跟踪，异步重排时回车仍作用于用户当前选中的项目。 [现有 Input 匹配与诊断](2026-12-11-workflow-input-design.md)

列表快捷键独立于每个工作流的直达快捷键，可以在设置里配置。升级后原有直达键照常工作。新工作流可以只从列表启动，直达键设为可选。保存快捷键时由宿主检查两种绑定的冲突。直达键触发「打开输入框」类型时，直接显示该工作流的输入框。

```mermaid
flowchart TD
    Press[按下列表快捷键] --> Snapshot[记录原应用与输入上下文]
    Snapshot --> List[显示工作流列表]
    List --> Match[已匹配输入]
    List --> Form[打开输入框]
    List --> Miss[未匹配输入]
    Match --> Run[运行所选工作流]
    Form --> Submit[提交并校验输入]
    Submit --> Run
    Run --> Result[结果或审阅]
    Miss --> Reasons[缺失模态与匹配失败原因]
```

## 两种 Input 启动方式

**先有数据**沿用现有可编程 Input。Agent 决定入口、必需模态、回退顺序和匹配说明。列表启动时只预检这类工作流的 Input。用户选中一项才执行下游节点、发出模型请求和建立正式运行记录。

**先开输入框**由 Agent 根据工作流目标声明要收集的字段、必填项、控件提示及可用的输入方式。文本可键入或粘贴，图片可粘贴、选文件或截图，音频可选文件。宿主生成固定控件并在提交时校验实际模态和大小。如果工作流需要额外的条件判断，可在提交后运行 Input 脚本。校验未通过时保留用户已填的数据，并在输入框里显示原因。产品默认优先为明确需要用户补充数据的需求生成这种方式，列表顺序仍按上表。用户通过对话描述意图，Agent 负责写入工作流定义。

建议在下一版工作流格式中加入显式的交互式 Input。每个工作流继续只有一个 Input 节点，下游继续接收现有的 `Data`，首版表单沿用单一文本、音频字段和共享的图片／视频字段。已有版本 3 至 5 进入「先有数据」路径，旧版固定来源由兼容层按原有规则取数。包含交互式 Input 的新包要求支持该格式的客户端。应用内 Agent 和外部 Workflow Skill 在实现时一并更新。 [工作流 Input 与 Data 定义](../backend/src/modules/workflow/definition.rs) · [Workflow Skill 的 Input 契约](../skills/synumi-workflow/references/scripted-input.md)

## 启动会话与现有宿主

1. **先保留原应用上下文。** Rust 宿主收到全局快捷键后记录原应用的窗口、焦点和剪贴板版本及复制年龄。需要焦点文本的工作流共用一次原控件读取，在列表取得焦点前准备好当前输入框和选中文本的快照。列表取得焦点后，预检只读这个快照，避免读到 Synumi 自己。剪贴板延迟到脚本实际请求时读取，并核对按键时的版本。文件也按脚本请求读取，使用本次会话首次取得的副本。 [快捷键与审阅宿主](../frontend/src-tauri/src/host.rs) · [现有取数实现](../frontend/src-tauri/src/workflows/acquisition.rs)
2. **共享读取，隔离运行。** 同一次列表会话按入口、入口修订和模态缓存读取结果。每个工作流独立评估自己的 Input，预检限制并发、等待时间及暂存大小。慢项显示检查状态，超时后提供原因。用户点击已匹配项时，宿主核对列表会话和工作流修订，只把该项验证通过的数据带进正式运行的工作区。其他候选的内容随会话关闭释放。
3. **交接到现有执行和审阅。** 先有数据的路径直接提交已匹配结果。先开输入框的路径等待「运行」，再把校验通过的数据交给同一执行入口。需写回的路径必须持有原控件的可验证快照，由宿主恢复并核对原输入，最终依旧由用户按 Apply。输入框和截图提供的数据走显示或复制。列表取得焦点属于当前启动会话，切到其他应用、关闭列表、会话过期或启动新会话会使原列表失效。输入框可以衔接本机文件选择器或截图编辑器，返回时保留已填字段。
4. **把运行权留在宿主。** 列表窗口通过 Tauri IPC 接收行状态和诊断摘要，使用会话 ID 和工作流 ID 发出选择请求。灰色行的操作只查询诊断。候选数据、原控件快照和运行权限留在宿主。诊断沿用现有内存结构。 [现有 Tauri 窗口能力](../frontend/src-tauri/capabilities/review.json)

## 截图和标注

「数据入口 → 图片」增加「截图」。需要图片的输入框也可以调用同一个截图工具。用户点截图后拖选区域，确认后进入编辑器。首版支持单块显示器内框选、重新裁剪、自由画笔、箭头、矩形和撤销。标注按原图像素对齐，预览可以缩放，导出时合成一张 PNG。

| 编辑器操作 | 结果 |
| --- | --- |
| **复制图片** | 把标注后的图片写入系统剪贴板，可直接粘贴。后续工作流可通过现有剪贴板图片入口匹配，复制时间以点击复制成功为准。 |
| **保存 PNG** | 使用系统保存对话框将标注后的图片存到用户选定的位置。 |
| **使用此图** | 从工作流输入框进入时可用，将图片带回该表单并预览。用户点「运行」后才交给下游。 |

截图是用户主动提供图片的方法。Agent 可以在表单中启用这个控件。列表预检和 Input 脚本只读取用户已经提供的图片。取消选区或编辑时，宿主释放本次临时图像。主动复制截图应记为一次用户复制，与现有的建议结果复制保留各自的来源标记，确保「15 秒内复制的图片」规则可以使用截图。 [当前图片入口分类](2026-12-12-input-acquisition-categories.md)

- **Windows** 由原生连接层使用 Windows Graphics Capture 取得所选显示器的单帧并裁切，在启动时检查设备是否支持。框选和编辑窗口由 Synumi 提供，确认后避开选区遮罩和自身窗口。复制时提供 PNG 及标准位图格式，以便现有剪贴板读取器和外部应用读取。 [Microsoft 屏幕捕获](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture) · [按显示器创建捕获目标](https://learn.microsoft.com/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createformonitor) · [Windows 剪贴板格式](https://learn.microsoft.com/en-us/windows/desktop/dataxchg/clipboard-formats)
- **macOS** 由原生连接层使用 ScreenCaptureKit。macOS 14 起可用 `SCScreenshotManager`，现有最低支持的 macOS 13 可通过 `SCStream` 取一帧后停止。首次点击截图时走系统屏幕录制授权，权限拒绝时在截图入口显示恢复方式。系统剪贴板写入 PNG 类型。 [Apple 截图接口](https://developer.apple.com/documentation/screencapturekit/scscreenshotmanager) · [Apple 屏幕捕获与权限](https://developer.apple.com/documentation/screencapturekit/capturing-screen-content-in-macos) · [SCStream](https://developer.apple.com/documentation/screencapturekit/scstream) · [PNG 剪贴板类型](https://developer.apple.com/documentation/appkit/nspasteboard/pasteboardtype/png)

## 开发顺序和验收

1. 先接入全局列表、三组排序和灰色行诊断。验证快捷键前选中的文本在列表取得焦点后依旧可用，且未被选中的工作流没有产生模型调用、写回或运行历史。
2. 接入交互式 Input 和表单，验证空剪贴板、无选区时仍可打开表单，只有有效提交才启动。回归旧版流程、直达键冲突、取消、过期和原稿变化后的写回保护。
3. 接入屏幕选区和标注编辑器。在 Windows 和 macOS 实机验证权限拒绝、取消、混合缩放、标注导出、跨应用粘贴，以及「复制截图后按全局键」能进入已匹配组。再验证截图回填输入框后走正常提交和结果交付。
