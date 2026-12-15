# 独立文件输入开发方案

开发方案 · 2026-12-15 · [产品设计与首版范围](2026-12-15-workflow-file-input-design.md)

以本地提交 `a44ec96` 为设计基线。下文保留原开发方案。两阶段已实现，最终接口、与提案的差异及实际检查范围见[实现与验收记录](2026-12-15-workflow-file-input-implementation.md)。

## 1. 协议和版本

[图定义](../backend/src/modules/workflow/definition.rs)目前按版本区分固定来源、脚本化 Input 和交互式 Input。建议新增 **v7**，沿用 v5 的脚本化 Input 结构和宿主生成表单的机制。单独升级版本能让旧客户端在导入时明确拒绝新能力，避免将原件误作媒体读取。

| 层 | 约定 | 校验 |
| --- | --- | --- |
| 来源 | 复用 `Input::File` 和 `sources: {"orders":"file"}` | `orders` 是别名。本机绑定指向入口实例，包内无路径。 |
| 输入类型 | 新增 `Modality::File`，序列化为 `file` | 仅 v7 可声明。只允许固定文件入口或宿主提供的 `$form`。显式调用 `input.read("orders", "file")`。 |
| 必填 | 复用 `modalities` 与 `requires` | 必填是允许集合的子集。文件可选时仍要有至少一项有效输入。单个字段不接受数组。 |
| 连线 | 新增 `Field::File` 和 `Data.file` | 允许 Input、Branch 输出，Branch、Program 接收。支持 `present(file)`。每条执行路径同一字段至多一个有效来源。 |
| 表单 | 扩展 `form_fields` 提供「文件」字段，只允许 `FormMethod::File`。展示本地化的 Input 节点说明。 | 与媒体字段分开。沿用本机启动条件。 |
| 下游 | Program 可读入原件，返回已有字段。LLM 和 Output 不接收 `file` | 拒绝 Program 构造文件输出、LLM 声明 `file`、非法连线和直接写回。v7 首版只开放 `show`、`copy`、`review`。 |

v3–v6 的入口、媒体嗅探、脚本默认模态推断和导入行为保持不变。在图校验中覆盖所有出现位置，包括条件的递归子项，不能只检查 Input。旧图不自动升级。Agent 仅在需要原件时生成 v7，编辑已有工作流时保留无关节点、参数和脚本。旧版自定义表单如不能无损映射，保留原图并提示差异，不能直接改版本号。

### 最小示例

三个代码块分别对应 `workflow.json`、`scripts/input.js` 和 `scripts/count.js`。示例只统计数组长度，无需模型或 npm。图里的 `routes` 控制执行顺序，`wires` 决定数据可见范围。

```json
{
  "version": 7,
  "name": "统计订单记录",
  "nodes": [
    {
      "id": "input", "type": "input", "name": "订单文件",
      "description": "选择一份不超过 1 MiB 的 UTF-8 JSON 数组文件。",
      "script": "scripts/input.js", "sources": { "orders": "file" },
      "modalities": ["file"], "requires": ["file"]
    },
    {
      "id": "count", "type": "program", "name": "统计记录",
      "description": "解析整个数组并统计记录数。",
      "script": "scripts/count.js"
    },
    {
      "id": "result", "type": "output", "name": "显示数量",
      "description": "显示本次统计结果。", "action": "show"
    }
  ],
  "routes": [
    { "from": "input", "to": "count" },
    { "from": "count", "to": "result" }
  ],
  "wires": [
    { "from": "input", "to": "count", "field": "file" },
    { "from": "count", "to": "result", "field": "text" }
  ]
}
```

```js
async function run(input, parameters) {
  const source = input.hasFormInput ? "$form" : "orders"
  const result = await input.read(source, "file")
  if (result.status === "ok") {
    if (result.data.file.size <= 1024 * 1024) return { status: "ready", data: result.data }
    return {
      status: "no_match",
      missingModalities: [],
      failedChecks: [{
        source, modality: "file", condition: "订单文件不超过 1 MiB", reason: "超出本步骤的文本解码上限"
      }]
    }
  }
  return {
    status: "no_match",
    missingModalities: ["file"],
    failedChecks: [{
      source, modality: "file", condition: "已提供可读取的订单文件", reason: result.reason
    }]
  }
}
```

```js
function run(input, parameters) {
  const text = synumi.readFileText(input.file)
  let rows
  try {
    rows = JSON.parse(text)
  } catch {
    throw new Error("订单文件的 JSON 格式无效")
  }
  if (!Array.isArray(rows)) throw new Error("订单文件的顶层必须是数组")
  return { text: `共 ${rows.length} 条记录` }
}
```

示例刻意把 JSON 校验放在 Program。打开工作流列表时不执行解析。文件本身可用但 JSON 损坏时，报告应定位到 `count`，不能显示「缺少文件」。

## 2. 从本机文件到只读快照

### 数据和权限

脚本看到的 `input.file` 是只读描述对象，例如 `{"name":"orders.json","size":245760}`。名称只取文件名，大小按原始字节计。扩展名仅供筛选，格式判断由解析器完成。原始字节、绝对路径和可跨会话使用的标识均不进入该对象。

建议在后端增加 `file_input.rs`。用 `Arc<[u8]>` 持有不可变原件，宿主保存来源、入口修订及所属会话。运行时的文件引用与对外序列化的描述分离。**仅有描述不能获得读取权**。现有 `Data` 同时用于执行、JSON 和记录，不能把反序列化成功视为授权。

1. 在 [Input 桥接](../backend/src/modules/workflow/acquisition.rs) 中，借鉴已有的 `WeakMap` 来源登记方式。为每次成功读取返回的嵌套 `data.file` 对象登记本次读取对应的私有索引。脚本合并文字和文件时可以构造新的外层对象，但必须保留文件对象本身。
2. 宿主在 JSON 序列化前取得文件对象的登记信息，反序列化后复核字段是否一致，用登记的快照重建有效输入。未登记、篡改、跨请求、来源失配或序列化前后增删文件一律拒绝。保持原有焦点文本身份检查独立，文件不能产生 `original_source`。
3. [执行器](../backend/src/modules/workflow/executor.rs) 根据活跃连线传递引用。Program 的 QuickJS 上下文只绑定本节点实际收到的快照。普通脚本和 ES 模块使用相同检查。其他节点无法通过猜测文件名、复制描述或工作区 API 读取原件。

不要直接复用 `Media.path`。已有脚本允许对运行工作区相对路径读写，宿主还会收集工作区产物并保存媒体轨迹。将原件放入该目录会让原件生命周期、只读约束和历史留存难以独立控制。

### 获取和移交

| 阶段 | 需要修改的行为 |
| --- | --- |
| 入口读取 | 在[文件读取](../backend/src/modules/workflow/media.rs)的媒体识别之前按显式 `Modality::File` 分流。只打开用户选择或绑定的普通文件，拒绝目录和特殊设备。阻塞读取移出 UI 线程。按同一打开句柄读取，上限加一字节探测溢出，比较读取前后元数据和实际长度。可检测的变化返回 `source_changed`，不承诺文件系统级原子快照。 |
| 列表匹配 | 扩展[宿主 Reader](../frontend/src-tauri/src/workflows/acquisition.rs) 的入口 ID、修订、模态缓存。同次匹配重复读取复用同一结果，沿用列表最多 8 个非文本缓存项的保护。文件快照在每个采集会话额外限制为合计 64 MiB，读取前预留预算，失败释放。超限提示用户单独启动。 |
| 选择运行 | [启动器](../frontend/src-tauri/src/host/launcher.rs) 校验会话、工作流修订和触发状态。在 `copy_collected_data` 中只移交当前匹配结果引用的快照，释放无关候选。专属快捷键、试获取与试跑走同一套有效性检查。 |
| 表单 | [表单宿主](../frontend/src-tauri/src/host/form.rs) 复用 `File`、`Remove`、`Submit` 操作。宿主持有附件，界面只接收显示数据。替换成功后原子切换，取消或失败保留旧项。校验窗口、请求、修订和附件代次，丢弃迟到的选择结果。 |
| 提交 | 扩展 `input_data_modalities`、`validate_selected_input` 和 `submit_form_input`。表单只读本次提交，别名回退的真实来源仍为 `$form`。校验失败保留可更正输入，取消、超时、结束或会话替换后释放引用。 |

空文件、文件不存在和读取中变化沿用 `empty`、`file_missing`、`source_changed`。增加 `file_too_large` 表示大小不合条件，增加 `file_budget_exceeded` 表示会话资源不足。前者属于 `InputMiss`，后者属于 `InputFault`。权限拒绝、绑定缺失、读取故障、伪造结果沿用现有故障码。用户明确提供的无效附件在提交前报错。脚本返回 `no_match` 时每个缺失必填项都要有对应的 `failedChecks`。

## 3. Program 读取接口

在 [QuickJS 宿主](../backend/src/modules/workflow/program.rs) 中提供下列同步方法。Input 脚本仍只做选择和基本条件检查。新方法无需新增文件系统权限，也不接收路径。

| 提议接口 | 行为 |
| --- | --- |
| `synumi.readFileText(input.file)` | 首版建议最多 1 MiB，严格 UTF-8，去掉一个开头的 UTF-8 BOM，保留换行。非法编码返回 `file_encoding_invalid`，超限返回 `file_text_too_large`，不返回半份文本。 |
| `synumi.readFileBytes(input.file, offset, length)` | 返回独立的 `Uint8Array` 副本。偏移从 0 开始，长度 1 至 256 KiB，参数均为安全整数，超出文件范围报 `file_range_invalid`。最后一段取剩余长度。 |

单次解码上限用于控制 QuickJS 的峰值内存。大于 1 MiB 的原件可按块读完，完整 JSON 解析还受脚本内存和时间预算约束。不得逐块独立解码跨块的 UTF-8 字符。脚本输出仍受 `MAX_TEXT` 的 128 KiB 限制。复用现有超时、取消和内存限制，每次读取检查运行状态。拒绝伪造对象与未连线访问，字节副本被修改不能改变宿主快照。

现有 [工作区 API](../backend/src/modules/workflow/workspace.rs) 和真实操作开关保持原有边界。原件不可自动进入模型请求。脚本能主动生成派生数据，正式运行也可请求网络，因此界面不能仅凭图中没有 LLM 就宣称完全本地。预览仍需显式开启真实脚本网络和剪贴板操作，模型步骤的调用单独提示。

## 4. 编辑、记录与分发

- **设置与入口**。在 [工作流编辑器](../frontend/renderer/workflows.js)、[Dashboard](../frontend/renderer/settings.html)、[输入表单](../frontend/renderer/input-form.js) 和[画布](../frontend/workflow-graph/)增加文件类别、独立附件、大小、必填状态和错误提示。区分输入类型集合与模型能力集合。核对 Windows、macOS 选择器能选无扩展名文件。名称用文本节点展示，不注入 HTML。更新 [i18n](../frontend/renderer/i18n.js) 和三语 README。新增运行时资源加入 Tauri 显式清单。
- **固化与导入**。在[宿主](../frontend/src-tauri/src/workflows.rs)核对表单模式可无固定绑定固化，匹配模式检查来源。仅切换条件不改图。保留草稿和已固化绑定的隔离。同步 [bundle](../backend/src/modules/workflow/bundle.rs) 与 [Skill 打包工具](../skills/synumi-workflow/scripts/package_workflow.py) 的版本、输入脚本及可选依赖锁校验。禁止导出样本或机器配置。
- **Agent 与预览**。同步[图编辑规则](../backend/src/modules/workflow/author.rs)、[宿主绑定](../frontend/src-tauri/src/workflows/authoring.rs) 和 [Skill 契约](../skills/synumi-workflow/references/scripted-input.md)。沿用对话附件的别名和修订检查，区分固定绑定与一次性测试。仅提供创作所需的附件描述，不自动传原件。合成样本模拟命中和缺失，真实本机试跑需使用当前会话所选文件。不得将文件正文当作 Agent 指令。
- **历史与复测**。[轨迹](../backend/src/modules/workflow/trace.rs)、[运行记录](../frontend/src-tauri/src/workflows/records.rs)和[测试用例](../frontend/src-tauri/src/workflows/test_cases.rs)只为原件记录存在标志、大小及需重选状态。对 `report`、节点输入输出、错误和操作目标分别检查脱敏，尤其防止异常带出正文。保留既有派生结果与工作区产物的留存规则。凡原运行使用过文件，禁用无原件的直接重放，即使该字段可选。重选后重新校验和试跑，不回读旧路径。已有无文件记录和样本照常复测。

## 5. 开发顺序和退出条件

1. **先打通后端**。实现 v7 校验、只读引用、执行器和两个 QuickJS API。使用合成快照跑通上述最小图，拒绝越权连线。此时不向用户生成 v7 包。
2. **接入桌面**。实现固定文件、表单、列表、直接快捷键和试跑。完成记录脱敏、释放和重选流程后，再开放入口。两种启动方式得到同一结果。
3. **开放创作与交换**。Agent 能创建、编辑、测试和固化，Skill 能打包。用隔离配置导出再导入，核查包内容及旧版本回归。实现时另记实际验证结果。
4. **单独交付文档解析**。优先评估本地 PDF 文字层、DOCX 正文与表格、XLSX 指定区域。格式未通过验收前不向 Agent 宣告可用。

### 后续解析器的接口边界

建议把格式识别、范围提取和模型输入组装拆开。解析器只接收只读快照、所选范围和资源预算。文件名用于提示，解码器按实际内容校验。返回的块保留位置，调用方再选择哪些内容放入 `text`。下面是候选的内部结果，不能直接作为 v7 的 Program 输出。

```json
{
  "format": "pdf",
  "status": "partial",
  "requestedPages": [1, 2],
  "blocks": [{ "page": 1, "type": "paragraph", "text": "本月订单汇总" }],
  "warnings": [{ "page": 2, "code": "no_text_layer" }]
}
```

完整性相对请求范围判断。全部成功返回 `complete`，部分成功返回 `partial` 并列出遗漏，无法提取返回 `failed`。默认只有 `complete` 可以继续。若工作流明确允许部分结果，须保留警告并展示遗漏。DOCX 以段落或表格序号定位，XLSX 以工作表和坐标定位。超过文本预算时要求缩小范围或分块处理。

为解压总量、条目数、嵌套层级、页数和解析时间设限，禁用宏、外部引用和自动联网。用合成文件分别验证加密、损坏、扫描件、混合文字层、表格空值和公式缺少缓存值。选定解析库前比较两平台的提取准确性、内存峰值、许可证和打包体积。

## 6. 验收矩阵

以下是原测试计划，各项实际覆盖情况见[验收记录](2026-12-15-workflow-file-input-implementation.md)。

| 用例 | 通过标准 |
| --- | --- |
| 完整性 | 用超过 128 KiB 且小于 1 MiB 的合成 JSON 验证末条和总数。对含零字节、无扩展名和媒体文件的原件分块重组，与输入逐字节相同。重复读取和修改返回副本不改变结果。 |
| 边界 | 测试 0、1、16 MiB、16 MiB + 1 字节，文本解码和分块上限两侧、负数、溢出、无效 UTF-8、BOM、截断 JSON 和超长输出。区分获取、解码、解析和输出失败。 |
| 来源与分支 | 同一图分别用固定文件和表单启动，文件与说明可同时到达。可选文件缺失走正确分支。伪造描述、跨会话、错误别名、非法连线、重复来源和 Program 返回文件均被拒绝。 |
| 一致性与并发 | 匹配后替换源文件，本次仍用原快照，下次读取新版。覆盖读取中变化、权限拒绝、会话预算、关闭后迟到的选择、过期修订、并行候选及取消释放。 |
| 隐私与交付 | 使用不回显内容的合成工作流，检查请求、报告、轨迹、产物及导出包中无原件、路径或隐式正文。未匹配时正式记录和模型调用均为零。预览关闭真实动作，审核仅可复制，无原文件修改。 |
| 兼容与界面 | v3–v6 原包和旧记录回归，v7 含锁和无锁包往返。核对三语、键盘焦点、列表与专属快捷键、替换失败、重新选择、切换条件不触发 Agent、草稿不影响固化版。 |

实现后在仓库根目录执行以下检查，模型请求用本地模拟服务。宿主测试和检查分别在 Windows x64、Apple Silicon macOS 运行。

```sh
cargo test --manifest-path backend/Cargo.toml
pnpm --dir frontend test
pnpm --dir frontend build
cargo test --locked --manifest-path frontend/src-tauri/Cargo.toml
cargo check --locked --manifest-path frontend/src-tauri/Cargo.toml
git diff --check
```

如修改原生选择器，分别运行 `cargo test --manifest-path frontend/platforms/windows/Cargo.toml` 和 `cargo test --manifest-path frontend/platforms/macos/Cargo.toml`。依照 [Windows 指南](../frontend/README.md) 和 [macOS 指南](../frontend/README.macos.md) 在隔离配置的打包应用内验证 WebView2、WKWebView、系统选择器、文件权限、快捷键和审核复制。自动化测试、WebView 和实机结果分开记录。
