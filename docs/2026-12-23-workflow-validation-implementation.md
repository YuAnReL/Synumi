# 工作流校验与纠错实施记录

[设计与验收清单](2026-12-23-workflow-validation-design.md) · 基线 `b7c2ee8` · 2026-12-23

## 第一阶段，动作结构

旧诊断可能只报告整个补丁或首个节点无效，模型无法区分缺键、错误类型和非法枚举。[动作解码](../backend/src/modules/workflow/author.rs)仍以原有类型为准。只有解码失败时，[字段诊断](../backend/src/modules/workflow/validation/schema.rs)才检查更具体的位置，覆盖动作、脚本、全部十种补丁操作、参数、测试规则和声明。顶层动作的枚举与响应 schema 共享。新增 `stage`、`scope`、`reason`、`op`、`allowed` 及关联路径等信息供同轮纠错使用。

[上下文组装](../backend/src/modules/workflow/author/context.rs)在预算允许时仍传完整拒绝回复。空间不足时优先提取缺失值所属的操作或最近可用父对象，兼容对象与编码字符串。未知键和任意值不写入诊断。补丁出边来源不一致时，同时指出具体元素和所属操作的来源字段。没有新增接受条件、额度、持久化原文或格式迁移。

Windows 后端 117 项通过。新增测试按真实读取器交叉核对合法操作、必填字段、错误类型、额外键及可省略的依赖项。覆盖单个代码块、Unicode、无效传输、嵌套 JSON、紧凑上下文及原文隔离。

## 第二阶段，候选图与修改来源

[节点诊断](../backend/src/modules/workflow/validation/schema/node.rs)在实际读取失败后识别输入变体、字段、方法与节点类型。表单入口直接复用能力目录。合法旧图片表单仍补全三种方法。混合或旧格式无法可靠区分时保留父路径。

[候选图诊断](../backend/src/modules/workflow/validation/graph.rs)关联重复节点、重复连线、冲突脚本和分支出口，定位不支持的表单入口。补丁基于副本完整执行后再检验，按节点身份或出边来源追溯操作，重复写入或来源不明时省略来源。修改前后的必填模态变化以事实记录在[变更历史](../frontend/src-tauri/src/workflows/authoring/history.rs)，不会拒绝用户要求的可选输入。

Windows 后端 120 项、宿主 80 项通过，跳过原有公网 TLS 探测。Apple Silicon macOS 后端 121 项、宿主 73 项通过。两端宿主编译检查通过。包括节点重排、同一目标重复修改、非法表单方法、脚本冲突及可选字段变更回归。
