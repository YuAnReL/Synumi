"use strict";

// Fixed, local sample deliverables. The demo never opens the user's files.
const demoSamples = (() => {
  const names = ["会议纪要.docx", "任务清单.xlsx"];
  const minutes = [
    "会议纪要",
    "新版界面已通过评审，周五开始内测。",
    "设计组负责交付图标，开发组跟进反馈。",
    "",
    "后续安排",
    "周三前，设计组交付新版图标和标注。",
    "周四，开发组完成联调并准备测试包。",
    "周五，项目组开启内测，收集并整理反馈。",
  ].join("\n");
  const tasks = [["时间", "负责人", "任务"], ["周三", "设计组", "交付图标和标注"],
    ["周四", "开发组", "完成联调并准备测试包"], ["周五", "项目组", "开启内测并整理反馈"]];

  // Store the very small OOXML fixtures without compression. No CDN or network requests.
  const encoder = new TextEncoder();
  function zip(entries) {
    const data = [], directory = [];
    let offset = 0;
    const u16 = n => [n & 255, (n >>> 8) & 255];
    const u32 = n => [...u16(n), ...u16(n >>> 16)];
    for (const [path, content] of entries) {
      const file = encoder.encode(path);
      const bytes = typeof content === "string" ? encoder.encode(content) : content;
      let crc = -1;
      for (const byte of bytes) {
        crc ^= byte;
        for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
      }
      const fields = [20,0,0,8,0,0,0,0,33,0, ...u32(~crc), ...u32(bytes.length), ...u32(bytes.length), ...u16(file.length),0,0];
      data.push(80,75,3,4,...fields,...file,...bytes);
      directory.push(80,75,1,2,20,0,...fields,...Array(10).fill(0),...u32(offset),...file);
      offset = data.length;
    }
    const count = u16(entries.length);
    return Uint8Array.from([...data,...directory,80,75,5,6,0,0,0,0,...count,...count,...u32(directory.length),...u32(offset),0,0]);
  }

  const root = "http://schemas.openxmlformats.org/";
  const rel = root + "officeDocument/2006/relationships";
  const main = type => root + type + "ml/2006/main";
  const relations = (target, kind) => `<Relationships xmlns="${root}package/2006/relationships"><Relationship Id="rId1" Type="${rel}/${kind}" Target="${target}"/></Relationships>`;
  function office(type, parts) {
    const overrides = parts.map(([path,, kind]) =>
      `<Override PartName="/${path}" ContentType="application/vnd.openxmlformats-officedocument.${type}ml.${kind}+xml"/>`).join("");
    return zip([
      ["[Content_Types].xml", `<Types xmlns="${root}package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>${overrides}</Types>`],
      ["_rels/.rels", relations(parts[0][0], "officeDocument")],
      ...parts.map(([path, body]) => [path,body]),
      ...(type === "spreadsheet" ? [["xl/_rels/workbook.xml.rels",relations("worksheets/sheet1.xml","worksheet")]] : []),
    ]);
  }
  function files() {
    const paragraphs = minutes.split("\n").map(line => `<w:p><w:r><w:t>${line}</w:t></w:r></w:p>`).join("");
    const rows = tasks.map((row,i) => `<row r="${i+1}">${row.map((cell,j) =>
      `<c r="${"ABC"[j]}${i+1}" t="inlineStr"><is><t>${cell}</t></is></c>`).join("")}</row>`).join("");
    return [
      office("wordprocessing", [["word/document.xml", `<w:document xmlns:w="${main("wordprocessing")}"><w:body>${paragraphs}</w:body></w:document>`, "document.main"]]),
      office("spreadsheet", [
        ["xl/workbook.xml", `<workbook xmlns="${main("spreadsheet")}" xmlns:r="${rel}"><sheets><sheet name="任务清单" sheetId="1" r:id="rId1"/></sheets></workbook>`, "sheet.main"],
        ["xl/worksheets/sheet1.xml", `<worksheet xmlns="${main("spreadsheet")}"><cols><col min="1" max="3" width="28" customWidth="1"/></cols><sheetData>${rows}</sheetData></worksheet>`, "worksheet"],
      ]),
    ];
  }
  function download(index) {
    const samples = files();
    const data = index === undefined ? zip(names.map((name,i) => [name,samples[i]])) : samples[index];
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([data], { type: "application/octet-stream" }));
    link.download = names[index] ?? "会议资料.zip";
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  }
  return { names, minutes, download };
})();
