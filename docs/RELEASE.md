# Release 记录

## v0.1.0（2026-12-28）

- GitHub 仓库：<https://github.com/lugabee-labs/wangke-helper>
- GitHub Release：<https://github.com/lugabee-labs/wangke-helper/releases/tag/v0.1.0>
- 发布包：`dist/wangke-helper-v0.1.0-win64.zip`
- 发布包 SHA256：`2c97895e035552fccc8ee1b69c3ad73d68afdb82d256301b93bd514fadeaceff`
- `wangke.exe` SHA256：`29fdd2a515387b09ad2969be8b510027d208d645bb060b046c601069bfac0e80`
- 解压后目录：`wangke-helper-v0.1.0-win64/`
- 内容：`wangke.exe`（8,728,064 字节，x64，静态 CRT，仅系统 DLL）、`config.example.json`、`README.md`、`LICENSE`、`THIRD-PARTY-NOTICES.md`、`docs/USER-GUIDE.md`、`docs/PLATFORM-NOTES.md`、`docs/QA.md`。
- 发布包 SHA256 / exe SHA256 以 `dist/SHA256SUMS.txt` 为准（每次 `build.ps1` 重新打包后更新）。
- 复验记录：
  - `pwsh -NoProfile -File build.ps1 -Jobs 2`：测试 26/26 通过；release 构建成功；干净目录 `--smoke` 输出 `status: ok`、exit 0。
  - 将最终 zip 解压到 `target\qa-unzip-中文 路径`（路径含中文与空格），从用户目录执行解压后的 `wangke.exe --version`、`--smoke`，exit 0，配置/进度/日志路径均指向 exe 所在目录。
  - `python qa/pe_imports.py target/release/wangke.exe`：PASS，仅 Windows 系统 DLL（无动态 CRT 依赖）。
- 未包含：`target/`、Rust 源码、`.pdb`、真实 Cookie、`docs/research/upstream/` 上游快照（避免带入第三方大文件与潜在敏感示例）。
- 升级/回滚：保留旧 zip 即可回滚；`config.json` 含未知字段保留逻辑，向前兼容。
