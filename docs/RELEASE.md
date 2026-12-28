# Release 记录

## v0.2.0（2026-12-28）

- GitHub Release：<https://github.com/lugabee-labs/wangke-helper/releases/tag/v0.2.0>（随本次推送创建）
- 发布包：`dist/wangke-helper-v0.2.0-win64.zip`（3,885,546 字节）
- 发布包 SHA256：`2d6293eca500b74e9a3f2203b2c27afb01d18d3ed843471863a8f916ffe48bf3`
- `wangke.exe`（8,763,904 字节）SHA256：`5b7c5e520792f34e33cc30695f098f4d944fc3b6b55a66271d0b6e68de5f274f`
- 变更摘要：
  - 合并 PR #4（#1 学习通跳转链逐跳 Set-Cookie、#2 雨课堂学校域时长/课名/昵称）并修正审核发现：严格重定向语义、`media_url` 探测、`media=null` 兜底标注、无进度接口返回 paused 而非伪装完成、无 Cookie 受限 CDN 探测、严格 mp4 box 解析、移除调试输出与硬编码示例。
  - 实现 #3：`AccountSession` 账号级 run 会话共享 `HttpClient`/CookieJar；回退 PR 中有进度覆盖风险的多 EngineHandle 提交。
  - 版本 0.2.0；测试 36/36；新增 CI workflow、CHANGELOG、http_redirect 测试与学校域回归测试。
- 复验：`build.ps1 -Jobs 2` 测试全绿、静态 CRT release 构建成功、干净目录 smoke 成功；zip 解压到含中文与空格的路径后 `--version`/`--smoke`/`--headless` 退出码符合预期；PE 检查仅系统 DLL。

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
