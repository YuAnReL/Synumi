# 工作流 Agent 与 LLM 节点的推理强度

2026-12-23 · 基线 `c9d1b21` · [此前的 OpenRouter Agent 设置](2026-12-23-openrouter-agent-reasoning.md)

## 需求与行为

创作、提取信息和综合分析对推理深度的需求不同。用户可以让创作 Agent 用高强度生成草稿，让第一个 LLM 节点低强度提取数据，再让第二个节点高强度分析。设置不需要 Agent 改写工作流，也不改变输出 token 上限、超时或验收规则。

- 所有现有接入方式在模型服务的高级选项提供工作流 Agent 推理强度。未独立设置时保留原行为。选择「服务商默认」时省略推理参数。只有草稿创作、编辑、修复请求应用 Agent 覆盖值。连接测试和手动试跑后的验收建议保持原有行为。
- 在画布的 LLM 节点详情，或工作流模型配置的节点列表中调整。两个入口显示同一份编辑状态。历史图不提供修改入口。每个节点默认继承当前工作流选用的模型配置，和 Agent 的强度无关。手动试跑、自动试跑和用历史样本重跑使用编辑值，保存前正常启动仍使用已保存值。
- 未设置独立值的旧工作流无需迁移。节点强度随本地工作流设置保存，导入导出 `.synumi` 不包含这些选择。内置润色也可以更改节点强度，定义仍然只读。

## 请求协议

| 接入方式 | 独立强度的传递方式 |
| --- | --- |
| ChatGPT 账号、OpenAI API | [Responses API](https://developers.openai.com/api/docs/guides/reasoning) 的 `reasoning.effort`。旧账号配置未显式设置时保留原先的 `none` |
| OpenRouter | [统一推理参数](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens)中的 `reasoning.effort`，沿用 `exclude: true`。选择关闭时用 `enabled: false` |
| OpenAI 兼容接口 | Chat Completions 的 `reasoning_effort`。实际支持范围取决于服务商 |
| Anthropic | 支持[自适应思考](https://platform.claude.com/docs/en/build-with-claude/thinking/adaptive)的模型使用 `thinking.type=adaptive` 和 [`output_config.effort`](https://platform.claude.com/docs/en/build-with-claude/effort)。解析响应时将思考、签名与可见文本分开，保留工具调用及异常终止检查 |

[提供商客户端](../backend/src/providers.rs)对已识别的旧 Claude 3.7、4、4.1、4.5 系列使用[固定推理预算](https://platform.claude.com/docs/en/build-with-claude/extended-thinking/reference)。按低、中、高、很高、最高分别分配最大输出的 10%、25%、50%、65%、80%。这些比例是本应用的映射，最低 1,024 token。若输出上限不大于预算，客户端在发送前返回输出上限错误。默认设置不启用该映射。

[设置页面](../frontend/renderer/settings.js)与[节点列表](../frontend/renderer/workflows.js)共用选项生成逻辑。根据服务商及本地可识别的模型 ID 筛选，例如 OpenRouter GLM-5.3-Flash 仅提供低、高、最高，直连 Claude 4.6 不提供很高。无实时模型目录同步。自定义别名、其他思考模型或个别路由可能忽略或拒绝某些参数。优先保留原默认值，不能保证所有型号支持所有档位。

## 数据流与校验

1. [后端设置](../backend/src/settings.rs)校验 `workflow_agent_reasoning_effort` 和节点档位。Agent 选项沿用已有字段，创建工作流配置副本时移除。[宿主](../frontend/src-tauri/src/module_host.rs)提供模型和服务商标识供界面选择档位。
2. [工作流存储](../frontend/src-tauri/src/workflows.rs)将 `node_efforts` 作为以 LLM 节点 ID 为键的本地映射。缺省等价于空映射。拒绝未知节点、非模型节点和非法值。模型配置不兼容时提示重新选择。仅变更强度时复用原图定义。
3. [创作循环](../frontend/src-tauri/src/workflows/authoring.rs)保留仍为 LLM 的同 ID 节点设置，删除消失或已换类型的节点设置。草稿修订标识纳入非空映射，避免将旧试跑误当成新配置的验证。空映射兼容旧修订标识。
4. [执行器](../backend/src/modules/workflow/executor.rs)先按节点声明选定文本或图文模型，再在本次调用的配置副本上应用节点强度，不改动共享配置。画布[详情面板](../frontend/workflow-graph/inspector.jsx)和列表均在操作进行时禁止编辑。

## 已验证

- Windows x64 后端 126 项、宿主 84 项通过，按原配置跳过可选公网 TLS 探测。Apple Silicon macOS 后端 127 项、宿主 77 项通过。两端宿主编译检查通过。
- 前端构建及 95 项测试通过。覆盖多服务商设置、图文分流、节点间隔离、试跑与保存载荷、保存后重开、旧设置、草稿修订、自动修复后试跑、Claude 流式与普通响应。
- Windows WebView2 和 macOS WKWebView 使用构建后的画布及模拟宿主，检查两个节点保持不同档位、详情与列表同步、焦点、三语布局与保存载荷。直接从文件加载无法导入画布模块，改用 WebView2 本地虚拟域名与 Mac 本机回环服务后均通过。
- 未使用真实模型、真实账户或完整打包应用。自动化检查验证了参数和界面行为，未测不同推理强度下的成功率、时延和费用。
