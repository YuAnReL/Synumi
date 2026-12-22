# OpenRouter 工作流模型设置

2026-12-22 · 基线 `dd2e180` · [图片传递协议](2026-12-22-workflow-image-provider-contract.md)

## 目标与行为

用户在生成前确定模型。此前只有一个模型 ID，使用 OpenRouter 时还要手动声明图片能力。现在在**模型服务**选择 OpenRouter 后，可编辑文本和图文两个 ID。新配置均默认 `openai/gpt-6-luna`。在 [OpenRouter 模型目录](https://openrouter.ai/api/v1/models)核对了 [GPT-6 Luna](https://openrouter.ai/openai/gpt-6-luna) 的 ID 和文字、图片输入声明。OpenAI API、ChatGPT 账号和 Anthropic 沿用单模型界面。

| 调用位置 | 使用的模型 |
| --- | --- |
| 工作流生成 Agent、文本润色 | 全局文本模型 |
| 只声明文本的 LLM、只处理本地解析后文档内容的 LLM | 工作流配置中的文本模型 |
| 声明 `image` 的 LLM，包括纯图片和图文输入 | 工作流配置中的图文模型 |
| 程序、分支和输出 | 引擎不会为这些节点选择 LLM |

例如用户上传小票，识别节点声明 `image`，后续总结节点只声明 `text`。识别使用图文 ID，总结使用文本 ID。截图、粘贴和打开文件的选择不影响模型。即使只有一个节点需要图片，也不会把图片自动发送给其他节点。缺失必需输入或图文模型请求失败时不会改用文本模型。

## 实现

- [配置解析](../backend/src/settings.rs)保留 `model` 供文本模型和单模型服务使用。仅 OpenRouter 接受可选的 `openrouter_image_model`。双模型配置要求两个 ID 非空，各不超过 256 字符，不能包含空白或控制字符。[桌面设置](../frontend/src-tauri/src/model_settings.rs)只保留允许的配置字段。两个 ID 共用同一个 OpenRouter 端点和凭据。
- [设置页](../frontend/renderer/settings.js)仅为 OpenRouter 展示双输入框，保存前检查必填项。保存并测试连接仍只调用文本模型。自定义图文 ID 是用户声明，软件不自动发起额外的付费图片验证。
- [工作流宿主](../frontend/src-tauri/src/module_host.rs)在打开新草稿或导入工作流时，为当前配置生成本机副本。相同内容复用同一 ID，配置改变后得到不同 ID。原始密钥仍在本地凭据库或由环境变量提供。副本只保存配置与凭据引用。工作流修订、测试、冻结和正式执行沿用已有的本地 profile 引用。模型选择和凭据不进入 `.synumi`。
- [工作流编辑器](../frontend/renderer/workflows.js)在首次生成前选中副本。空白草稿在用户修改并保存服务商设置后刷新。已开始生成的草稿保留原副本。工作流模型配置展示两个 ID，节点详情显示该节点对应的模型。
- [引擎](../backend/src/modules/workflow/executor.rs)只依据已定稿节点的 `modalities` 取对应 ID，沿用同一输出上限，记录实际请求的模型。图中无服务商字段。[能力声明](../backend/src/modules/workflow/media.rs)为双 ID 配置提供图片支持，并补充常用直连 GPT 和 Claude 系列的内置图片能力。音频和视频继续使用已有显式确认规则。

## 兼容与限制

已有 OpenRouter 全局配置保留原文本 ID，新建工作流和设置页为缺少的图文 ID 补上 Luna。打开设置不会重写原文件。未迁移旧工作流，原有具名配置仍按保存时的 ID 和已确认的能力执行。原先跟随全局的工作流仍跟随全局。若要让已有工作流采用新的固定配置，在工作流模型配置中选择新的配置副本并保存。

更换 ID 时应确认模型、权限和服务商可用性。模型目录的输入声明无法保证特定账号或路由可用。文本连接测试不代表图片推理成功。

## 验证

- Windows 后端 106 项、Mac 后端 107 项通过。[本地接口测试](../backend/src/modules/workflow/image_model_tests.rs)使用两个不同的合成 ID 验证同一工作流中纯图或图文识别、后续文本总结、节点报告、输出上限及图片隔离。
- Windows 宿主 74 项通过，1 项可选公网元数据测试按原配置忽略。Mac 宿主 67 项通过。两平台的 `cargo check --locked` 均通过。检查了配置持久化、旧配置加载、修改全局设置后旧副本保持不变。
- `pnpm --dir frontend test` 共 90 项通过。Windows WebView2 和 Mac WKWebView 均使用隔离页面与模拟宿主验证服务商切换、两个默认值、输入宽度、必填焦点、保存和新建工作流选中配置。
- 只读查询公开目录，未使用真实密钥发起推理，未构建发布安装包。
