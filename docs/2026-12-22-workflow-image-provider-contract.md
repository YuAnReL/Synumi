# 工作流图片如何传给不同模型

2026-12-22 · [输入与修改审查](2026-12-22-workflow-input-and-edit-audit.md) · [工作流规范](../skills/synumi-workflow/references/workflow-format.md)

后续更新见 [OpenRouter 工作流模型设置](2026-12-22-openrouter-workflow-models.md)。下文描述当时的单模型实现。新工作流可以在一份本地配置中固定文本和图文两个 ID，各节点按声明的输入类型使用对应模型。

图片的获取方式决定用户能用哪些控件。模型配置决定能否接收图片。请求协议决定图片在 API 中的字段位置。把三者分开，用户就可以更换兼容模型，保留原来的工作流和图片入口。

## 从输入到模型

1. [表单宿主](../frontend/src-tauri/src/host/form.rs)按允许的方式接收图片。上传文件走 `acquire_file`，截图和粘贴走 `acquire_bytes`。[媒体处理](../backend/src/modules/workflow/media.rs)依据字节签名识别 PNG、JPEG、GIF 或 WebP，在当次工作区保存副本。统一的是数据结构，图片保留原编码。
2. 工作流使用 `vision` 线。程序节点通过 `input.vision.path` 访问工作区内的图片，转交时返回 `{vision: input.vision}`。也可以从输入直接连线到 LLM。纯图片 LLM 声明 `"modalities":["image"]`。图文任务另加 `text` 及对应连线。
3. [执行器](../backend/src/modules/workflow/executor.rs)只读取节点声明的输入。发送前检查模型能力、文件所在工作区、媒体类别和声明是否一致。图片作为独立内容块传输，本地路径不会自动写入提示词。协议中的文本块用于携带结构化输入和参数，纯图片节点不需要用户另填文字。
4. [请求构造](../backend/src/providers.rs)按接入协议同时选择请求地址、消息结构和媒体块。原实现已经分别处理三种协议。本次将两处按服务商各自判断的逻辑合并，避免扩展时遗漏一处。无法映射的媒体类别会在发送前返回错误，防止音视频或未知类别误用图片字段。

| 本地配置 | 接口 | 一张图片所在位置与内容 |
| --- | --- | --- |
| OpenAI API、ChatGPT 账号 | [Responses](https://developers.openai.com/api/docs/guides/images-vision) | `input[0].content[1]` 中的 `input_image`，`image_url` 是带 MIME 的 Base64 数据 URL |
| Anthropic 直连 | [Messages](https://platform.claude.com/docs/en/build-with-claude/vision) | `messages[0].content[1]` 中的 `image`，`source` 包含 `type=base64`、`media_type` 和 `data` |
| OpenRouter、OpenAI 兼容接口 | [Chat Completions](https://openrouter.ai/collections/vision-models) | `messages[1].content[1]` 中的 `image_url`，`image_url.url` 是带 MIME 的 Base64 数据 URL |

表中下标对应 Synumi 的单图请求，正文在前。通过 OpenRouter 调用 Claude、千问或其他视觉模型时，均使用 OpenRouter 接口格式。当前一次工作流运行中的 LLM 节点共用所选工作流模型配置。工作流包不保存接入协议、模型凭据或图片数据。现有工作流、模型配置和包无需迁移。

## 能力确认与边界

[宿主](../frontend/src-tauri/src/module_host.rs)读取当前工作流选定的本地模型配置。内置规则可识别部分直连模型。OpenRouter 和兼容接口默认只声明文本。确认具体模型和端点支持图片后，可在工作流模型配置中勾选图片，保存并选用配置副本。这是用户声明，普通连接测试只发送文本。创作上下文中的 `model_input_capabilities`、冻结检查和执行检查使用该能力信息。

此前 OpenRouter 实验在隔离宿主中显式声明图片能力。成功记录说明当时选用的路由能处理对应样本，无法证明新安装时能自动识别视觉能力。当前没有为未知端点默认开启图片，也没有新增联网探测。文件签名检查不保证图片可完整解码，服务商仍可能限制格式、大小或动画。

## 验证

- [工作流回归测试](../backend/src/modules/workflow/image_model_tests.rs)让同一 PNG 分别通过临时文件与截图字节路径进入表单，经过真实程序节点，再到本地模拟的 OpenRouter 接口。检查图片字节、字段、纯图片输入和结果。另测未确认图片能力、伪装成 PNG 的视频和普通文本。
- 请求构造测试对五种配置使用同一个模型名，核对地址、文本块、JPEG 图片结构、非图片处理和纯文本请求。
- Windows 离线运行 `cargo test --manifest-path backend/Cargo.toml`，104 项全部通过。未调用付费服务，未实测原生文件选择器、系统截图或桌面账号授权。
