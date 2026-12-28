# 网课助手（wangke-helper）

用 Rust 写的 Windows 独立桌面客户端：**解压即用、单 exe、不需要浏览器扩展、不需要安装 Rust / Python / Node**。
支持 **学习通（超星）**、**智慧树（知到）共享课**、**雨课堂（yuketang.cn）** 三个平台的视频任务自动播放与进度上报。

> 仅用于管理自己的账号与学习辅助；请遵守所在学校与平台的规则。软件不提供账号密码/扫码登录，也不提供考试答题功能。

## 功能

- 三个平台统一界面：账号管理 → 课程中心 → 运行控制 → 设置 / 帮助
- Cookie 导入（从浏览器请求头复制整行），支持多账号、不同平台混用
- 账号级 run 会话（`AccountSession`）：一次运行内逐跳累积服务端下发的 Set-Cookie，跨调用保持会话粘性；账号之间互不串扰
- 多 run 并存：不同账号可分别点「开始」各自启动/停止，同一账号重复启动会被拦；同一进程内多个 run 共享 `ProgressStore`，不会互相覆盖进度
- 登录检测、课程 / 章节 / 视频任务拉取、平台侧与本地侧完成状态展示
- 按平台真实节奏上报进度（学习通 60 秒心跳、雨课堂 5 秒批量心跳、智慧树 300 秒主上报）
- 真实时钟节奏，不伪造时间戳；已完成/中断后自动断点续播、平台已完成自动跳过
- 完整手工重定向语义（逐跳 Set-Cookie、301/302/303 转 GET、307/308 保留 body、12 跳上限）与按 charset 解码
- 每日学习上限、活跃时段（支持跨午夜）、同时运行账号数、请求间隔、HTTP 代理
- 深色 / 浅色主题；配置、进度、日志全部保存在 exe 同级目录

## 解压即用（Windows 10/11 x64）

1. 解压 `wangke-helper-v0.2.0-win64.zip` 到任意目录（路径含中文/空格均可）
2. 双击 `wangke.exe`
3. 打开「账号管理」→「添加账号」：选择平台，粘贴浏览器请求头里的 Cookie，保存并等待“登录有效”
4. 打开「课程中心」：选择账号，点「加载章节」，勾选视频任务后点「开始所选」；或者直接点「开始整门课」/「全部开始」
5. 在「运行控制」查看实时进度与日志

详细步骤、三平台 Cookie 获取方法与常见问题见 [docs/USER-GUIDE.md](docs/USER-GUIDE.md)。

## Cookie 获取速查

- **学习通**：浏览器登录 `i.chaoxing.com` → F12 → Network → 刷新 → 任一请求 → Request Headers → 复制 `cookie:` 整行。必须包含 `_uid`（通常也有 `UID`、`_d`、`vc3` 等）。
- **智慧树**：登录后进入视频学习页（`studyvideoh5.zhihuishu.com`）→ F12 → Network → 任一 `studyservice-api.zhihuishu.com` 或 `onlineservice-api.zhihuishu.com` 请求 → 复制 `cookie:` 整行。必须包含 `CASLOGC`、`jt-cas`、`CASTGC`。
- **雨课堂**：打开你学校实际使用的雨课堂地址（看地址栏，如 `pro.yuketang.cn` 或 `xxx.yuketang.cn`）→ F12 → Network → 任一 `/v2/api`、`/mooc-api` 或 `/video-log` 请求 → 复制 `cookie:` 整行（需含 `sessionid`、`csrftoken`、`uv_id`/`university_id`）。把地址栏域名填到“雨课堂学校域名 / 服务地址”。

不要只复制 `document.cookie`：它拿不到 `HttpOnly` 的 `sessionid`、`CASLOGC` 等关键项。

## 能力边界（务必先读）

| 平台 | 已实现 | 未实现 / 需人工 |
|---|---|---|
| 学习通（超星） | Cookie 检测；课程/章节/视频任务；视频心跳（isdrag 3→2→4，md5 enc 签名）；以 `isPassed=true` 为完成判据；文档任务点展示 | 9010 风控验证码需在浏览器人工完成；章节测验/作业/考试不代做 |
| 智慧树（知到） | **共享课**课程列表（AES-128-CBC/EV 编码）；章节视频树；主进度上报；服务端 `watchState=1` 判据；弹题按接口答案标记提交 | 新形态 AI 智慧课、校内 hike 课、polymas 课程、考试/作业不在范围内；易盾 `-12` 需人工 |
| 雨课堂 | Cookie 检测；新版/旧版课程列表回退；章节视频；批量 `heartbeat`；进度确认 `completed=1` 或 `rate>0.95`；学校子域；课程名/昵称回退；时长兜底（API → mp4 `mvhd` → size 估算 → 900s） | 课件/讨论/作业/考试不在范围内；学校域若没有进度查询接口，心跳播完后只能提示到网页端核对，不会伪装完成 |

- 所有平台均未实现账号密码登录、扫码登录；Cookie 过期需重新复制。
- 平台接口和风控随时可能变化。若提示“接口已变化”或持续失败，请更新版本或提 issue。
- **自动化测试全部离线**：三个平台适配器都用本地 mock 服务回放了完整协议流程（见“测试”与 `docs/QA.md`）。v0.2.0 的学习通跳转 Cookie、雨课堂学校域修复来自 issue #1/#2 的真实账号反馈与 PR #4 的实测记录；本仓库 CI 不携带真实 Cookie，真实平台联调仍建议用自己的账号先看一个短视频核对。

## 数据与隐私

- 便携路径：配置 `config.json`、进度 `data/progress.json`、日志 `logs/wangke.log` 均在 `wangke.exe` 同级目录；可用环境变量 `WANKE_HOME` 覆盖数据目录（便于测试或多开隔离）。
- `config.json` 含 Cookie 明文，**请不要分享该文件或把真实 Cookie 提交到 git**。`config.example.json` 只有示例。
- 日志不包含 Cookie/Token；界面里账号 Cookie 以掩码显示。
- 删除便携目录即可完全清理。

## 命令行（排障 / 验收）

```
wangke.exe --version
wangke.exe --smoke
wangke.exe --help
wangke.exe --headless [--account 账号备注名或ID]
```
`--smoke`：初始化目录与默认配置后退出 0，用于验收绿色版可运行。
`--headless`：不打开窗口，直接运行配置里的全部（或指定）账号并打印事件日志；退出码 0 表示无失败。

## 从源码构建

需要 Rust 1.100+（stable，x86_64-pc-windows-msvc）。本机工具链在 `%USERPROFILE%\.cargo\bin`，如未加入 PATH 请先加入。

```powershell
cd wangke-rs
.\build.ps1            # 运行测试 -> 静态 CRT release 构建 -> 组装 dist/wangke-helper-vX.Y.Z-win64 -> 打 zip + SHA256 + 干净目录 smoke
# 或手工：
cargo test --workspace -j 2
$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release -p wk-app -j 2
```

- 静态 CRT（`+crt-static`）只用于 release 构建，避免绿色版依赖 VCRUNTIME140 等；测试构建不设此 flag（Windows 下同时编译 test/common 模块会触发 rustc E0462）。
- 低内存机器请加上 `-j 2`（或 `CARGO_BUILD_JOBS=2`）。
- 依赖：egui/eframe 0.29、reqwest 0.12、scraper、aes/cbc/base64、serde、md-5 等；全部从 crates.io 获取，无 Node/Python 运行时依赖。
- CI：`.github/workflows/ci.yml` 在 windows-latest 上执行 `cargo test --workspace --locked`、静态 CRT release 构建与干净目录 `--smoke`。

## 目录结构

```
wangke-rs/
├─ Cargo.toml                     workspace（crates/wk-core + crates/wk-app）
├─ build.ps1                      测试 + release 构建 + 打包
├─ config.example.json            示例配置（无真实 Cookie）
├─ CHANGELOG.md                   版本变更记录
├─ crates/
│  ├─ wk-core/                    纯 Rust 协议内核（可独立测试）
│  │  ├─ src/model.rs             平台/账号/课程/任务/事件模型
│  │  ├─ src/http.rs              手贴 Cookie 注入、Set-Cookie 回写、代理、端点覆盖
│  │  ├─ src/storage.rs           config/progress/logs 便携存储 + 原子写 + 损坏恢复
│  │  ├─ src/platform/mod.rs      PlatformAdapter trait + AccountSession（run 级账号会话）
│  │  ├─ src/engine.rs            多账号并发、单账号串行、取消、每日上限、活跃时段
│  │  ├─ src/platform/chaoxing.rs 学习通协议
│  │  ├─ src/platform/zhihuishu.rs 智慧树共享课协议
│  │  ├─ src/platform/yuketang.rs 雨课堂协议
│  │  └─ tests/                   三平台本地 mock 端到端回放测试
│  │     └─ http_redirect.rs      重定向逐跳 Cookie / 方法规则 / 循环 / 受限公开探测测试
│  └─ wk-app/                     eframe/egui 桌面客户端（二进制名 wangke）
├─ docs/
│  ├─ USER-GUIDE.md               用户手册与 FAQ
│  ├─ PLATFORM-NOTES.md           各平台实现范围、端点对应、已知限制
│  ├─ QA.md                       验收矩阵、测试证据、已知风险
│  └─ research/                   三平台协议取证资料与脱敏 fixture（来源索引见 upstream/_sources.md）
└─ dist/                          打包输出（发布 zip 与 SHA256，git 忽略）
```

## 测试

```
cargo test -p wk-core -j 2
```
包含：
- 单元测试：Cookie 解析/合并/脱敏、配置往返与损坏恢复、未知字段保留、设置夹取、活跃时段跨午夜、URL 覆盖、学习通 enc 签名格式、mArg 括号解析、雨课堂心跳事件字段、智慧树 EV 编码与 watchPoint 等。
- v0.2.0 新增：HTTP 逐跳 Set-Cookie、301/302/303/307/308 方法规则、304 不跟随、循环上限、无 Cookie 受限读取、charset 解码；跨调用账号会话 Cookie 持久化；雨课堂学校域 mvhd 时长探测、`media=null` 估算兜底、无进度接口的 paused 行为；mp4 box 解析边界。
- 本地 mock 集成测试（不联网、不需要真实账号）：`chaoxing_mock`、`yuketang_mock`、`zhihuishu_mock` 分别模拟平台端点、会话、加密表单/签名、节拍与状态变化，验证「登录检测 → 课程列表 → 章节/任务解析 → 完整播放 → 平台确认完成 → 进度持久化 → 二次运行跳过」。
- 具体 PASS 结果、未覆盖范围与风险见 `docs/QA.md`。

## License

MIT。第三方依赖许可见发布包内 `THIRD-PARTY-NOTICES.md`。
