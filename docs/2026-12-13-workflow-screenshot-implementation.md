# 工作流截图、标注和图片交付

第三阶段给数据入口增加手动截取图片的能力。用户可以从「数据入口 → 图片」打开编辑器，也可以从提供截图方式的交互式图片字段打开。两处共用选区和标注流程。 [产品设计](2026-12-12-workflow-launcher-and-screenshot-design.md) · [开发文档](2026-12-12-workflow-launcher-and-screenshot-development.md)

## 捕获和编辑

- 宿主把选区限制在发起窗口所在的显示器。选区用显示器宽高的比例表示。原生连接器按实际帧尺寸换算边界并裁出 PNG，左边和顶边向下取整，右边和底边向上取整。确认后隐藏选区窗口，获取一帧并关闭捕获会话。 [宿主](../frontend/src-tauri/src/host/screenshot.rs)
- Windows 使用 Windows Graphics Capture 读取对应显示器的帧，再通过 Direct3D 读出选区。macOS 使用 ScreenCaptureKit，并从采集过滤器中排除 Synumi 的窗口。macOS 14 起使用单帧接口，macOS 13 取第一个完整流帧。捕获与屏幕授权分开处理，系统拒绝时界面提供打开系统设置的操作。 [Windows 连接器](../frontend/platforms/windows/src/screenshot.rs) · [macOS 连接器](../frontend/platforms/macos/src/screenshot.m)
- macOS 使用目标显示器的 AppKit 屏幕坐标放置选区和编辑器。选区覆盖整块显示器，编辑器在可用区域居中。捕获分辨率取自当前显示模式的像素尺寸，2× 屏幕保留全分辨率。 [Apple 屏幕坐标](https://developer.apple.com/documentation/appkit/nsscreen) · [Core Graphics 显示模式](https://developer.apple.com/documentation/coregraphics/cgdisplaymode?language=objc)
- macOS 捕获期间保留拥有焦点的选区窗口，ScreenCaptureKit 排除 Synumi 的窗口。这样在切换到编辑器时可以保留窗口焦点。Windows 等待选区隐藏后再读取桌面帧。
- 编辑器支持自由画笔、箭头、矩形、颜色、裁剪和撤销。标注与裁剪使用图片像素坐标，预览按窗口缩放。重新框选或取消会释放旧编辑状态。专用窗口只持有截图命令权限，宿主校验窗口、会话和操作阶段。交付前重新解码 PNG，检查大小和尺寸。 [共享编辑器](../frontend/renderer/screenshot.js) · [截图窗口权限](../frontend/src-tauri/capabilities/screenshot.json)

## PNG 交付和工作流兼容

| 操作 | 行为 |
| --- | --- |
| 复制图片 | Windows 发布 PNG 和 DIB，macOS 发布 PNG。宿主按系统剪贴板版本记录用户触发的复制，脚本可以继续使用 `lastCopyAgeMs` 做 15 秒判断。 |
| 保存 PNG | 系统对话框选择路径，再将合成后的图片写入该路径。Windows 在独立线程运行保存对话框，让 WebView 消息循环保持响应。取消后继续编辑。 |
| 使用此图 | 将合成后的图片交给发起截图的图片字段并显示预览。用户点「运行」后，宿主按表单契约校验并提交。 |

版本 6 的交互式图片字段可以声明 `"screenshot"` 获取方式。Agent 负责按任务需求生成字段定义。现有版本 3 至 5 沿用原有数据来源，脚本可以从剪贴板入口读取已复制的截图。工作流包携带字段声明，截图由本机表单会话持有。 [图定义](../backend/src/modules/workflow/definition.rs) · [表单宿主](../frontend/src-tauri/src/host/form.rs) · [Skill 参考](../skills/synumi-workflow/references/interactive-input.md)

## 验证记录

- Windows 使用锁定依赖通过宿主检查和发布编译。宿主测试 39 项通过、1 项按原配置跳过，Windows 连接器测试 6 项通过。隔离 WebView2 实例已核对真实桌面选区的合成色块，并检查画笔、撤销、矩形、箭头和裁剪结果。系统保存对话框写出的 PNG 与编辑器导出的字节一致，独立 WinForms 能从剪贴板读取图片。工作流快捷键在 15 秒内匹配，超时后回退到文件。「使用此图」回填预览，用户提交后只运行一次。取消截图时没有创建工作流运行。
- macOS 使用锁定依赖通过宿主检查及发布编译。宿主测试 34 项通过，连接器测试 1 项通过。共享核心测试 44 项通过，打包器测试 4 项通过。渲染层和模拟服务测试 45 项通过。
- Mac 的 1× 和 2× 屏幕分别测得 2560×1440 和 2256×3008 捕获像素。使用真实 AppKit 窗口双向验证选区范围和编辑器位置，再用这两种尺寸的合成帧验证裁切的颜色和像素尺寸。 [原生定位和裁切测试](../frontend/platforms/macos/tests/screenshot_layout.m)
- 在 Mac 上调用原生剪贴板写入一张 27×19 的合成 PNG。独立 AppKit 进程从系统剪贴板读回相同字节，解码后的像素尺寸一致。
- 在未获得录屏权限的 Mac 测试进程中调用实际捕获连接器，得到权限拒绝且没有返回图像。
- 开启录屏权限后，在 Mac 的 1× 屏幕捕获真实合成窗口、画笔标注并复制。独立 AppKit 进程读取了 200×120 的标注 PNG。测试中重新激活了编辑器，随后调整了 macOS 捕获期间的窗口焦点处理。该修复通过 macOS 锁定构建、34 项宿主测试和 Windows 锁定检查。
- 焦点修复后的 Mac 验收包已在 1× 和 2× 屏幕上捕获同样大小的合成选区，独立 AppKit 进程读到 200×120 和 400×240 的标注 PNG。两轮完整复测中编辑器自动取得焦点。另在交互式表单中使用截图并确认预览出现，点击「运行」后显示预期结果，关闭结果后记录恰好一次成功运行和一张 PNG 附件。
- Mac 验收包取得辅助功能权限后，已通过全局列表快捷键获取焦点原稿和显式 Apply 写回验收。 [启动器验证记录](2026-12-12-workflow-launcher-first-stage.md#验证)
- Mac 的截图编辑器打开原生保存对话框，选定目录并保存后，独立 AppKit 进程从文件解码出 200×120 的 PNG，核对了合成底色和画笔标注。
- Mac 验收包的取数试运行在截图复制后的 15 秒内读到了 200×120 的剪贴板图片。超过 15 秒后，同一套 Input 规则回退到 27×19 的本地文件。
- Windows 在两块活动显示器同时连接时通过混合缩放实测。2560×1440 的主屏使用 100%（96 DPI），2256×1504 的副屏使用 200%（192 DPI）。在每块屏幕上，从数据入口和表单发起截图均捕获到合成窗口的 270×50 物理像素选区，原始底色一致。标注并裁剪后，原生保存对话框均写出 164×38 的 PNG，其字节与编辑器导出一致，独立 WinForms 进程也读到了复制后的图片。
- 在两块 Windows 屏幕上分别触发全局快捷键，均在复制后 15 秒内匹配剪贴板截图。等待超过 15 秒后，按同一套规则回退到本地文件。表单截图回填后显示预览，用户显式提交才产生一次运行。取消截图时没有创建工作流运行。

在连接了不同缩放屏幕的 Mac 上，可以从仓库根目录运行隐藏窗口的几何和裁切测试。它使用合成帧，无需录屏授权。

```sh
test_dir=$(mktemp -d)
xcrun clang -fobjc-arc -mmacosx-version-min=13.0 \
  frontend/platforms/macos/tests/screenshot_layout.m frontend/platforms/macos/src/system.m \
  -framework AppKit -framework ApplicationServices -framework CoreImage -framework CoreMedia \
  -framework CoreVideo -framework ScreenCaptureKit -framework Security -framework ServiceManagement \
  -framework UniformTypeIdentifiers -o "$test_dir/screenshot-layout"
"$test_dir/screenshot-layout"
```
