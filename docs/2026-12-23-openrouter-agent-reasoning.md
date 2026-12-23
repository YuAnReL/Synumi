# OpenRouter 工作流 Agent 推理强度

2026-12-23 · 变更前版本 `ca1c963`

## 起因与依据

[上一轮 GLM 实验](2026-12-23-glm-relaxed-limits.md)没有显式传递推理强度。推理占输出 token 的 86.6%，但历史响应没有记录路由最终使用的档位。用户需要能单独调整草稿生成时的推理量，并保留执行节点原先的参数。

本次读取的 [OpenRouter 模型目录](https://openrouter.ai/api/v1/models)中，`z-ai/glm-5.3-flash` 的 `reasoning.default_effort` 是 `max`，`supported_efforts` 为 `max`、`high` 和 `low`，`mandatory` 为真。[智谱官方路由](https://openrouter.ai/api/v1/models/z-ai/glm-5.3-flash/endpoints)声明支持 `reasoning` 和 `reasoning_effort`。[智谱文档](https://docs.z.ai/guides/capabilities/thinking-mode)也说明这款模型无法关闭思考。当前目录不能证明历史请求实际执行过哪个档位。

## 设置与调用

在 OpenRouter 的高级选项中，新增「工作流 Agent 推理强度」。[设置页](../frontend/renderer/settings.js)按文本模型 ID 展示选项，切换图文模型不改变它。GLM-5.3-Flash 及其带冒号后缀的路由提供低、高、最高三档。其余 OpenRouter 模型提供[通用档位](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens)，具体支持情况取决于模型与供应商。切换文本模型时不兼容的独立选择回到跟随通用设置。

| 选择 | 本地 `workflow_agent_reasoning_effort` | 草稿请求 |
| --- | --- | --- |
| 跟随通用推理强度 | 缺省 | 沿用原有 `model_reasoning_effort`，包括原来未指定的情况 |
| 服务商默认 | `default` | 忽略通用值，省略 `reasoning` |
| 指定强度 | 如 `low` | 发送 `reasoning.effort`，并沿用 `exclude: true` 隐藏推理内容 |
| 关闭（其他模型可选） | `none` | 发送 `reasoning.enabled: false` |

[后端设置](../backend/src/settings.rs)校验服务商和独立档位。[草稿请求](../backend/src/modules/workflow/author.rs)在本次请求的设置副本上覆盖强度，涵盖创建、修改和纠错。[宿主](../frontend/src-tauri/src/model_settings.rs)保存本机偏好，复制新工作流配置前移除该字段。已有设置无需迁移。工作流节点、连接测试和手动试跑后的验收建议保持原有行为。请求时限、响应字节上限和输出 token 上限均不变。

## 验证和限制

- Windows 后端 123 项、宿主 83 项通过，按原配置跳过一次可选公网 TLS 探测。Apple Silicon macOS 后端 124 项、宿主 76 项通过。两端宿主编译检查均通过。模拟接口核对了请求载荷、继承、服务商默认、无效档位和非草稿请求隔离。
- 前端 93 项通过。Windows WebView2 和 macOS WKWebView 均用临时页面、实际渲染代码和模拟宿主检查了三语布局、聚焦、选项、保存回显与切换服务商。未运行完整桌面应用。
- 选项按本次查询结果在本地筛选，未加入联网同步。原有通用推理设置保持原样，选择跟随时应确保该值适用于模型。只查询公开元数据，没有发起真实推理请求。隐藏推理内容不会自动减少推理计算，低档对速度、费用和成功率的影响尚未实测。
