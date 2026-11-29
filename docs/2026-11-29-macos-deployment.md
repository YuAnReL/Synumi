# Synumi macOS 部署记录

这份记录用于在 Mac mini 上复现当前构建、签名、传输、安装和验收流程。当前测试包面向 Apple Silicon，最低系统版本为 macOS 13.0。应用标识固定为 `com.wordrefiner.synumi`，测试包内的 `Synumi.app` 使用同一个 Apple Development 签名身份。

## 当前测试包

| 项目 | 记录 |
| --- | --- |
| 应用版本 | `0.1.0` |
| 版本来源 | 当前仓库的 `1cf7666`。构建时使用的提交名是 `1129a10`，两者的 Git 源码树相同。 |
| 工作区安装包 | `dist/synumi-macos-arm64-2026-11-29-1129a10/Synumi-macos-arm64-1129a10.dmg` |
| Mac 下载路径 | `~/Downloads/Synumi-macos-arm64-1129a10.dmg` |
| SHA-256 | `58fb7aab5c90b003741d63dfbf83f02bcb653c54f764ef1b6c54351a7b429eb7` |
| 当前安装 | 2026-11-29 在 macOS 26.5.2 上核对，`/Applications/Synumi.app` 的主程序与下载 DMG 内的主程序逐字节一致，签名校验通过。 |

构建和传输后分别计算了 SHA-256，两台机器上的 DMG 校验值一致。签名校验确认本次升级包与上一份开发证书签名版满足彼此的指定签名要求。

## 从源码构建

从 Windows 使用 `ssh mac-dev` 连接 Mac mini。Mac 上的项目目录是 `~/Developer/word-refiner`。构建使用 Apple Silicon 主机上的 Xcode 工具链、Rust 和 Node。选定要发布的 Git 提交后，在对应的 checkout 或隔离目录从仓库根运行以下命令。

```sh
cargo test --manifest-path backend/Cargo.toml
cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
cargo test --manifest-path frontend/platforms/macos/Cargo.toml
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs

MACOSX_DEPLOYMENT_TARGET=13.0 cargo build --locked --release \
  --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

系统盘空间不足时，可以在另一卷的隔离目录配置 `CARGO_TARGET_DIR`。本次曾使用外接盘上的临时 APFS 构建卷，签名前把已构建的可执行文件复制到 Mac 用户的项目暂存目录。由 Windows 归档传来的 `package-macos.sh` 曾被转成 CRLF，Bash 因此无法识别 `pipefail`。遇到这种情况，重新传输仓库中的 LF 原文件，再用 `bash -n` 检查暂存脚本。

## 开发签名和镜像校验

用 Mac 图形会话里的终端执行签名。此前通过 SSH 可以查到有效证书，但签名返回 `errSecInternalComponent`。本机终端使用同一张证书签署了两份代码哈希不同的测试包，两份包验签成功，也满足彼此的指定签名要求。

```sh
security find-identity -v -p codesigning

# 在本机终端选择已验证的 Apple Development 签名身份。
export SYNOMI_MACOS_SIGN_IDENTITY='<签名身份名称或证书指纹>'
target_dir="${CARGO_TARGET_DIR:-frontend/ui/tauri/src-tauri/target}"
revision="$(git rev-parse --short HEAD)"
output="dist/synumi-macos-arm64-$revision"
mkdir -p dist
bash frontend/ui/tauri/package-macos.sh "$target_dir/release/word-refiner-tauri" "$output"

codesign --verify --strict "$output/Synumi.app"
codesign -dvvv "$output/Synumi.app"
file "$output/Synumi.app/Contents/MacOS/word-refiner-tauri"
hdiutil verify "$output/Synumi.dmg"
shasum -a 256 "$output/Synumi.dmg"
```

打包需要一个新输出目录。遇到终端读取「下载」目录的系统权限提示时，可以把输入放到项目内的暂存目录再打包。用 `codesign -dvvv` 确认应用标识和 Apple Development 签名。以只读方式挂载 DMG 后，再验证镜像内的 `Synumi.app`。后续更新沿用同一 Bundle ID 和开发签名身份。以下命令可比较新旧应用的签名身份。

```sh
installed="/Applications/Synumi.app"
candidate="$output/Synumi.app"
installed_requirement="$(codesign --display -r- "$installed" 2>&1 | sed -n 's/^designated => //p')"
candidate_requirement="$(codesign --display -r- "$candidate" 2>&1 | sed -n 's/^designated => //p')"
test -n "$installed_requirement" && test -n "$candidate_requirement" &&
  codesign --verify --strict -R "=$installed_requirement" "$candidate" &&
  codesign --verify --strict -R "=$candidate_requirement" "$installed"
```

对外提供 DMG 时使用 Developer ID Application 签署应用，启用 Hardened Runtime，提交 Apple 公证并附加公证票据。Developer ID 证书由 Apple Developer Program 团队取得。当前包用于 Mac mini 开发测试。[Apple 站外分发说明](https://developer.apple.com/developer-id/) · [Apple 公证指南](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/)

## 传输、安装和回退

1. 用 `scp` 把经校验的 DMG 传到 `mac-dev:Downloads/`。文件名带提交标识，方便区分不同构建。传完后，用 Windows 的 `Get-FileHash -Algorithm SHA256` 和 Mac 的 `shasum -a 256` 比较两端文件。
2. 在 Mac 菜单栏退出当前 Synumi，打开「下载」里的新 DMG，把 Synumi 拖到「应用程序」并选择「替换」，再从「应用程序」启动。若需要回退，用同样步骤换回上一份已验证的签名包。上一次开发签名安装包保存在 `~/Downloads/Synumi-accessibility-flow.dmg`。
3. 通过 `codesign --verify --strict /Applications/Synumi.app` 校验安装，使用 `pgrep -fl '^/Applications/Synumi.app/Contents/MacOS/'` 检查进程。需要确认版本时，将安装后的主程序与下载 DMG 内的主程序用 `cmp` 比对。

应用设置在 `~/Library/Application Support/com.wordrefiner.synumi`，账号令牌和 API 密钥由 macOS 钥匙串管理。回退时只替换应用包，保留用户配置目录。验收用 `WORD_REFINER_TAURI_DATA` 和 `WORD_REFINER_TAURI_SETTINGS` 指向隔离路径。

## 系统权限和验收

- **菜单栏和窗口**已在 Mac mini 上看到原生菜单从副屏顶部菜单栏展开。安装后从菜单检查「如何润色」和「设置」，并从指南切到设置，确认设置来到前台。
- **辅助功能**在「设置 → 常规 → 辅助功能」点「打开系统设置」，授予「应用程序」里的 Synumi 权限，再回到 Synumi 点「重新检查」。Synumi 用 `AXIsProcessTrusted()` 判断当前进程是否实际获得权限。旧临时签名的条目如果开关已开启而程序仍显示未授权，从系统列表移除旧条目，再用「＋」添加当前应用。使用 Apple Development 证书的本次更新安装后，2026-11-29 的系统日志确认新版进程的辅助功能查询获准。[Apple 辅助功能 API](https://developer.apple.com/documentation/applicationservices/1460720-axisprocesstrusted?changes=_4) · [Apple 代码签名规则](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)
- **快捷键和输入**默认用 **⌘⌥R**。在支持的原生输入框用合成草稿验证出建议、明确应用和撤销，再验证切换应用或改动草稿会取消写回。网页或剪贴板流程走「复制建议」并由用户粘贴。系统剪贴板可能单独请求权限。
- **登录启动**在「设置 → 常规」开启「登录时启动 Synumi」。如显示等待批准，点「打开登录项设置」确认。隔离应用已通过系统注册和注销验证。最新版的启动验收仍需在退出 Synumi 后注销并重新登录，关闭「重新登录时重新打开窗口」的选项，登录后以新进程和启动日志确认系统自启。
- **模型服务**本次 Mac 宿主 21 项和渲染器及托盘 29 项测试通过。隔离 WebKit 使用模拟账号验证列表加载时显示 `gpt-6-luna`、失败时保存默认模型，以及刷新后改选。真实模型访问以服务端响应为准。

## 相关实现和记录

- [macOS 使用与构建指南](../frontend/ui/tauri/README.macos.md)
- [Mac 原生输入和系统接口](../frontend/platforms/macos/)
- [Mac 应用打包脚本](../frontend/ui/tauri/package-macos.sh)
- [macOS 桌面初版](2026-11-27-macos-desktop.md)
- [菜单栏和登录启动](2026-11-28-macos-menu-permissions-startup.md)
- [辅助功能授权流程](2026-11-28-macos-accessibility-settings.md)
- [ChatGPT 默认模型](2026-11-29-chatgpt-default-model.md)
