# 工作流 Input 直接输出文档

基线为 `6be3f6b`。[上一阶段](2026-12-15-document-upload.md)在选择文件时生成本地预览，工作流仍读取原始文件。固定绑定在实际运行时也只提供原始文件，脚本需要自行选择解析范围。现在，文档工作流通过第 8 版协议把获取方式、解析和工作流数据分开。

## 输入契约

| 层 | 职责 | 数据 |
| --- | --- | --- |
| 获取 | 用户在表单选文件，或 Input 读取已绑定的本地入口 | `file` 是入口类型和表单获取方法。文件名、路径和原始字节留在获取层。 |
| 解析 | 使用同一本地解析器读取支持的内容 | PDF 逐页文字、DOCX 正文及表格、XLSX 全部可见工作表、UTF-8 文本。 |
| 工作流 Input | 校验必填项、来源和解析结果 | `data.document` 包含 `format`、`status`、有序的 `blocks` 和 `warnings`。独立问题用 `data.text` 表示。 |

第 8 版 Input 声明示例

```json
{
  "id": "source", "name": "文档", "type": "input",
  "script": "scripts/input.js", "sources": {"report": "file"},
  "modalities": ["document"], "requires": ["document"]
}
```

[Input 脚本示例](../skills/synumi-workflow/references/scripted-input.md#document-input-version-8)使用 `input.read(input.hasFormInput ? "$form" : "report", "document")`。读取成功后直接返回原始的 `result.data`。如需用户问题，另外声明并读取 `text`，组合时沿用原文档对象。文档只读，复制或构造出来的对象无法通过来源校验。

## 实现与兼容性

- [获取层](../backend/src/modules/workflow/file_input.rs)在同一文件句柄上执行大小和变化检查。固定绑定每次获取都会重新读取，本次获取中同源同模态复用结果。[表单](../frontend/src-tauri/src/host/form.rs)保留选中时的解析结果，提交时只使用本次表单数据。用户取消或替换失败会保留原选择。
- [Input 运行时](../backend/src/modules/workflow/acquisition.rs)只向本次读取提供完整文档。QuickJS 中冻结文档及其嵌套对象，宿主验证对象身份及序列化内容，再取回对应的内存对象。报告及跟踪记录的文档字段仅保留格式和状态，重新试跑需要重新选取文件。单独输出到其他字段的内容仍按该字段原有规则处理。
- [图校验](../backend/src/modules/workflow/definition.rs)要求第 8 版有脚本式 Input、文件来源和文档模态。旧版第 7 版原件脚本仍可导入、运行和编辑。新版创作入口不再提供原件模态，旧工作流不会被自动改写。新版包需使用支持第 8 版的客户端。
- 这次只实现到 Input 输出。图校验拒绝文档连线、文档分支条件及第 8 版写回。Program、LLM 和 Output 没有新增文档消费能力。可在 Dashboard 试获取并查看摘要及本地摘录。完整工作流目前仍需通过独立字段或其他步骤产生文本结果。

## 验证与限制

- Windows x64 后端 63 项、宿主 47 项通过，按既有配置跳过 1 项可选测试。Apple Silicon macOS 后端 64 项、宿主 41 项通过。两端均通过锁定依赖的宿主检查。前端构建成功，Windows pnpm 和 macOS Node 各 62 项测试通过。macOS 上的 Python 打包测试 5 项通过。
- 回归覆盖表单和固定绑定的一致性、提交前文件被替换、1 MiB 文本末尾、独立问题、缺少必填项、伪造对象、跨版本混用、包往返、报告脱敏和旧工作流维护。
- 在隔离的 Windows WebView2 和 macOS WKWebView 打包测试副本中，使用合成 DOCX 和模拟选择器返回值。实际验证了文档页签、预览、绑定、入口探测和第 8 版工作流试获取。脚本读到表格单元格且未收到原始文件字段。未手动操作系统文件对话框，未实测全局快捷键或外部编辑器，未调用真实模型。
- 保留[原有解析上限](2026-12-15-document-upload.md)和缺失内容警告，不提供 OCR。固定绑定还受现有 5 秒 Input 超时和列表匹配预算约束。若解析耗时较长，可使用表单预先选取文件。文档超限或不可读时无法满足必填条件，不会回退到原件。
