# Synumi 工作流开发者指南：使用 npm 与 CommonJS 库

2026-12-18 · 开放给工作流作者和第三方工具开发者的文档草案 · [内部升级方案](2026-12-18-commonjs-upgrade.md)

**当前版本请选用纯 JavaScript ESM 库。** 计划中的 CommonJS 兼容功能让你继续用 `import` 引用更多 npm 包。你可以保留同一种工作流写法，由 Synumi 在本机处理依赖格式。下文以 `12222f1` 为当前基线，标为“计划”的示例尚不能用于该版本。

## 先判断库能不能用

| 库的特点 | 当前基线 | 计划 |
| --- | --- | --- |
| 纯 JS，入口为 .mjs 或声明了 type 为 module 的 .js | 可尝试，仍需检查间接依赖 | 保持支持 |
| 纯 JS，内部使用 require 和 module.exports | 不支持 CommonJS 入口 | 第一阶段支持可解析的静态依赖 |
| 同时提供 import 和 require 入口 | 优先检查 import 入口及其依赖 | 第一阶段按引用方式选择 |
| 依赖 Buffer、stream、zlib 等 | 无通用 Node.js 环境 | 第二阶段按具体方法和版本验证 |
| 依赖原生 .node 扩展、安装脚本或子进程 | 不支持 | 本轮不开放 |
| 使用任意运行时路径加载代码 | 无此兼容承诺 | 本轮只支持准备时可确定的依赖 |

判断时看三个层次：包的入口、它继续引入的库、实际调用的方法。包能下载，只说明依赖准备有了来源。能加载也不保证某个功能可以运行。例如，纯 ESM 图片库仍可能要求浏览器的 Canvas。

## 当前可参考的示例：统计数字

参见仓库中的[完整统计工作流](../skills/synumi-workflow/assets/statistics/)。它将 `d3-array` 固定在 `3.2.4`。下面是只计算均值的简化脚本，可替换示例中对应的 Program 脚本进行试验。

```js
import { mean } from "d3-array";

export function run(input) {
  const values = (input.text ?? "").split(/[,\s]+/).filter(Boolean).map(Number);
  if (!values.length || !values.every(Number.isFinite)) {
    throw new Error("请输入用逗号或空格分隔的数字。");
  }
  return { text: String(mean(values)) };
}
```

用 `2, 4, 9` 试跑，简化脚本应返回文本 `5`。再用 `2, x` 检查错误路径。原版示例还会返回数量、最小值和最大值。

### 如何准备和分享依赖

1. 在 Dashboard 编写时，让 Agent 声明确切的包版本。手工制作包时，把直接依赖写在 `dependencies/package.json`，例如 `"dependencies": {"d3-array": "3.2.4"}`。
2. 外部作者可以在该目录执行 `npm install --package-lock-only --ignore-scripts --registry=https://registry.npmjs.org/`。检查 lockfileVersion 为 3，完整依赖树带有来源和 SHA-512 完整性信息。修改版本后重新生成锁。
3. 按[工作流格式](../skills/synumi-workflow/references/workflow-format.md)打包。压缩包根目录放 workflow.json，脚本放 scripts/，清单和锁放 dependencies/。不附带 node_modules、转换缓存、密钥、真实样本、快捷键或本地文件绑定。
4. 导入后准备依赖，用 **Test draft** 测试实际调用，再执行 **Freeze workflow**。只测试输入获取无法验证 Program。对外分享时记录客户端版本、系统、包版本、所测方法和未覆盖分支。

## 计划中的写法：引用 CommonJS

假设一个示例包用下面的代码导出函数。

```js
// 依赖包内部
module.exports = { double: value => value * 2 };
```

第一阶段拟支持以下工作流写法。这里的 `example-cjs` 是占位名，不需要安装。实际使用时替换成已锁定的包名。

```js
import tools from "example-cjs";

export function run(input) {
  return { text: String(tools.double(Number(input.text))) };
}
```

默认导入对应包的 module.exports。如果包直接导出函数，就调用 `tools(value)`。如果导出对象，就调用对应方法。不要假定所有 CommonJS 属性都能作为命名导入。工作流自身继续使用同步 `export function run(input, parameters)`，不需要改写成 require 或返回 Promise。

## 实例：截图后切成九张 PNG

**当前限制。** `pngjs@7.0.0` 的入口使用 CommonJS，内部使用 stream、util、zlib 等能力。仅把 `import { PNG }` 换成默认导入，仍无法在当前版本执行。第二阶段将用此版本的同步读写路径做兼容性验收。

**工作流设计。** 选“始终打开，再输入”，在[交互式输入](../skills/synumi-workflow/references/interactive-input.md)中声明必填图片和 `methods: ["screenshot"]`。用户点击截图后提交。把 Input 的 `vision` 连到 Program，再把 Program 的 `text` 连到直接相邻的 `show` 输出。纯裁切不需要模型。

下列代码只演示现有结果交付方式。假设前一步已经生成九个有效的 PNG Base64 字符串，按从左到右、从上到下排列。这个辅助函数不负责解码和裁切。

```js
function saveTiles(tiles) {
  if (tiles.length !== 9) throw new Error("需要九张图片。");
  const files = tiles.map((encoded, index) => {
    const row = Math.floor(index / 3) + 1;
    const column = index % 3 + 1;
    const name = `tile_${row}_${column}.png`;
    synumi.writeBase64(name, encoded);
    return name;
  });
  return { text: "已生成九张图片。", files };
}
```

在最后一个 Program 中调用并返回 `saveTiles(tiles)`。只连线 text，files 用来声明结果图的展示顺序。每张 PNG 上限 16 MiB，合计不超过 32 MiB 和 3200 万像素。即使结果满足大小要求，解码过程仍可能超出脚本内存预算。

**如何自测。** 先用 10×8 的合成 PNG，确认末列宽 4、末行高 4，拼回后没有丢失边缘像素。再手动截图验证工具、结果预览和保存。提供样本只能证明处理逻辑，不代表已经测试系统截图权限。

## 排错与权限

当前界面可能只显示“JavaScript 执行失败”。先查运行报告中第一个失败节点的详情。下表给出排查顺序，第三阶段计划在冻结前提供更明确的定位。

| 看到的现象 | 优先检查 | 建议处理 |
| --- | --- | --- |
| 提示 CommonJS 不受支持 | 出错包是直接依赖还是间接依赖 | 选择提供可用 ESM 入口的版本或替代库，重新生成锁并试跑 |
| 找不到模块或导出 | 包的 exports、子路径和大小写 | 使用包公开的入口，检查导入方式与锁定版本是否一致 |
| Buffer 未定义或缺少内置模块 | 库要求的 Node.js API | 选择支持 Uint8Array 或提供独立纯 JS 实现的库 |
| 小图成功、大图失败 | 解码后的像素、内存、耗时和输出大小 | 缩小样本，逐张编码，及时释放中间数据 |
| 脚本成功但没有结果图 | PNG 文件名、实际写入位置和输出连线 | 检查最终 Program 的 files、非空 text 与 show 输出 |

库和工作流脚本遵守同样的权限。通过 `synumi.readBase64` 和 `synumi.writeBase64` 读写本次工作区。需要网络时使用宿主提供的 `http`，草稿试跑默认不启用真实脚本网络和剪贴板操作。普通预览中的模型节点仍可能请求配置的服务。不要为解决库兼容问题把用户截图改送到外部服务。

反馈兼容性问题时，提供最小脚本、依赖清单及锁、合成输入、预期结果和脱敏错误。请移除本地路径、账号、密钥和真实附件。
