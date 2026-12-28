# QA 验收报告（v0.2.0）

> 验收日期：2026-12-28（Asia/Shanghai）
> 环境：Windows 11 x64，rustc/cargo 1.100.1 stable-x86_64-pc-windows-msvc；自动化测试全部离线 mock，未使用真实平台账号。
> 结论：**本地自动化与发布验收 PASS**；真实平台线上行为以 issue #1/#2 的反馈与 PR #4 实测记录为参考，维护者本人未再使用真实账号复跑。

## 0. 本次版本（v0.2.0）修复与审核结论

合并了 PR #4（`fix: 跳转链 Set-Cookie 逐跳合并 + 雨课堂时长/课名/昵称兜底`），对应 issue #1、#2、#3。审核时发现并处理了以下问题：

| PR #4 内容 | 审核结论 | v0.2.0 处理 |
|---|---|---|
| 手工逐跳重定向 + 每跳合并 Set-Cookie（#1） | 方向正确，但原实现把**所有 3xx** 都当重定向并强制转 GET（304/300/305 也会误跟；307/308 丢 body），Location 绝对地址绕过 `base_url` 覆盖，body 读取错误被吞掉 | 仅 301/302/303/307/308 且带 Location 才跟；301/302/303 转 GET 丢 body（HEAD 保持），307/308 保留方法/body；Location 用当前 URL 解析并继续走 `base_url`；12 跳以上报明确 Network 错误；读取错误向上传播；新增 `http_redirect.rs` 4 条测试 |
| `HttpResponse.bytes` + `String::from_utf8_lossy` | 丢弃了原 reqwest `charset` 解码能力 | 按 `Content-Type` charset 用 `encoding_rs` 解码（GBK/GB18030 等），UTF-8 去 BOM，默认替换非法字节；单测覆盖 |
| `ykt_mp4_duration` Range 探测（#2） | `bytes[o..o+4]` 在截断数据上会 panic；直接 `windows(4)` 搜 `mvhd` 可能误判；用带账号 Cookie 的客户端请求第三方 CDN 会泄露 `sessionid`；CDN 忽略 Range 时会把整片读进内存 | 重写为严格 ISO BMFF box 解析（`ftyp→moov→mvhd`，v0/v1，64 位 box），截断/伪 `mvhd`/timescale=0 全部返回 None 且有单测；新增 `HttpClient::get_public_limited`：**不带 Cookie**、硬上限 1 MiB、仅对 `.mp4` 路径探测；CDN 使用 `Range` + 上限保护 |
| 时长兜底与 `watch_video` 不硬错（#2） | 只判断 `ccid`，已有 `media_url` 时不会探测；`media=null` 时 `load_course` 仍给 0 时长且无标注；进度接口不可用时最终仍按普通失败返回，语义含糊 | `load_course` 与 `watch_video` 都支持 `media_url`/playurl 探测；`load_course` 也落 900s 兜底并写 `duration_source`、`duration_estimated`，任务 detail 标“估算时长”；进度查询封装为 `Entry/Empty/Unavailable`，学校域无进度接口时发完心跳返回 `paused=true`（引擎 skipped 不计 failed）+ 明确提示“进度查询接口不可用，请在雨课堂网页端核对”，不伪造完成；`media=null` 场景有回归测试 |
| 课程名优先 `course.name`、昵称回退（#2） | 正确 | 保留并补充回归测试（`nickname:""` → `name`；班级组编号串 → 真课名） |
| 账号级 HTTP 状态（#3） | PR 未实现；其第二个提交改为多个 `EngineHandle` 并存，会各自持有 `ProgressStore` 快照整文件覆盖同一 `progress.json`（丢进度风险），且 UI 仍在任一 run 运行时禁用所有启动按钮，功能不完整 | 实现 **`AccountSession`**：一次账号 run 内 `check_session→list_courses→load_course→watch_video` 共享同一 `HttpClient`/CookieJar，跨调用累积 Set-Cookie；不同账号各自独立；适配器 trait 改为显式接收 `&HttpClient`，无状态可复用。多引擎提交先回退；后续 issue #5 确认需要多 run 并存后，合并 PR #6 骨架并补齐共享 ProgressStore、按账号预留/门控等（见下一行），最终为多 run 并存 |
| `WK_DBG` 调试输出 | 会在设置了环境变量时打印 jar 条目数、`_id`/`fid` 等元数据，生产不需要 | 删除 |
| `examples/cx_check.rs`、`ykt_check.rs` | 硬编码个人配置路径 `E:/Hermes/...`、固定课程 ID `31349898`，不适合作为公开仓库示例 | 重写为命令行或 `WANKE_CONFIG` 指定配置，`WANKE_ACCOUNT`/`WANKE_COURSE`/`WANKE_LIMIT` 可选；使用 `AccountSession`，不打印 Cookie，不硬编码路径/课程 |
| 版本/工程 | 缺 CI、缺变更记录、版本未升 | 版本 0.2.0；新增 `.github/workflows/ci.yml`（windows-latest：`cargo test --workspace --locked` + 静态 CRT release 构建 + 干净目录 `--smoke`）；新增 `CHANGELOG.md`；测试从 26 条增至 37 条 |
| 后续 issue #5 / PR #6（多 run 并存） | PR #6 仅把单槽换成 `Vec<EngineHandle>`，但 (a) 多个 run 各自加载/整文件覆盖同一个 `progress.json` 会丢进度；(b) `page_courses` 仍用 `running = !engines.is_empty()` 全局禁用开始按钮，无法依次启动三个账号；(c) `running_accounts` 只在异步 `AccountStarted` 事件到达后才登记，连点会重复启动同一账号；(d) 追加 run 时 `run_tasks.clear()` 会清掉正在跑的任务 | 合并 PR #6 骨架并补齐：`ProgressStore` 按路径进程内共享（单元测试覆盖交叉写不覆盖）；GUI `running_accounts` 启动前预留、`run_accounts` 按 run_id 兜底释放；页面按钮/勾选按当前账号判断；已有 run 时右上角变为“开始其余账号”，追加启动保留任务卡片；删除账号只拦正在运行的账号 |

## 1. 自动化测试

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo test --workspace -j 2
```

结果：**37 条全部通过，0 failed**（wk-app 无测试，编译通过；examples 编译通过）。

| 测试二进制 | 数量 | 结果 | 覆盖内容 |
|---|---:|---|---|
| `wk-core` 单元测试 | 26 | PASS | 既有 21 条 + `decode_text` charset/BOM、雨课堂 mp4 v0/v1/faststart 解析、非 faststart/伪 mvhd/截断/零 timescale 拒绝、仅 mp4 URL 探测、共享 ProgressStore 跨 run 不互相覆盖 |
| `chaoxing_mock.rs` | 2 | PASS | 真实流程：`/base` 仅首次下发 `cx_run=keepme`，后续非 `/base` 请求全部断言带该 Cookie（验证 `AccountSession` 跨调用 Cookie 持久化）；登录→课程→章节→心跳→完成→二次运行跳过；引擎端到端 |
| `http_redirect.rs` | 4 | PASS | 多跳 302 每跳 Set-Cookie 累积且最终响应也合并；302/303 转 GET 丢 body、307/308 保留 POST body；304+Location 不跟随；重定向循环明确报错；`get_public_limited` 不带 Cookie 且响应截断到上限 |
| `yuketang_mock.rs` | 4 | PASS | 既有正常主站流程（AccountSession）+ 缺 sessionid 报错；**学校域 ecut 场景**：空 nickname 回退 name、course.name 回退、`media` 仅 ccid/size 时经 playurl → Range mp4 mvhd 得 4s、CDN 探测无 Cookie、进度接口 `SYSTEM USER NOT FOUND/error_code=40000` → 不硬错不伪装完成，心跳达到时长后 paused，engine 记 skipped 不计 failed；**media=null 场景**：load_course 不失败，900s 兜底、`duration_source=fallback`、“估算时长”展示 |
| `zhihuishu_mock.rs` | 1 | PASS | AES 表单解密校验、EV 10 项编码、prelearningNote token、saveDatabaseIntervalTimeV2 → watchState=1、引擎端到端（改为 AccountSession） |
| **合计** | **37** | **PASS** | 三平台 mock 端到端 + HTTP 边界 + 学校域回归 + 共享进度存储 |

说明：mock 用 `heartbeat_interval_secs=Some(1)` 与短时长（2s/4s）加速，请求字段/节拍顺序与生产一致；生产默认分别为学习通 60s、雨课堂 5s（6 拍/批）、智慧树 300s 主上报（最小 60s）。`request_gap_ms=0` 仅用于测试。

## 2. 发布二进制验收（v0.2.0）

| 项目 | 结果 | 证据 |
|---|---|---|
| release 构建 | PASS | `build.ps1` 以 `RUSTFLAGS=-C target-feature=+crt-static`、`-j 2` 构建 `target/release/wangke.exe` |
| PE 架构/导入表 | PASS | `python qa/pe_imports.py`：x64；仅 Windows 系统 DLL（ADVAPI32/GDI32/KERNEL32/OPENGL32/USER32/api-ms-win-core-synch-l1-2-0/bcrypt/bcryptprimitives/crypt32/dwmapi/imm32/ntdll/ole32/oleaut32/secur32/shell32/shlwapi/uxtheme/ws2_32）；**无 VCRUNTIME/MSVCP/ucrtbase/api-ms-win-crt 动态依赖** |
| 干净目录 `--version` / `--smoke` | PASS | 仅复制 exe 到空目录并从其他 CWD 运行：`wangke 0.2.0`、`status: ok`、exit 0；`config.json` 与 `data/`、`logs/` 生成在 exe 旁 |
| `--headless` 基本路径 | PASS | 无账号退出 2 并提示；不可达 base_url 账号输出 `[ERROR] … 无法连接服务器`、`accounts_failed=1`、退出码 1，不崩溃不误报成功 |
| 发布 zip | PASS | `build.ps1` 生成 `dist/wangke-helper-v0.2.0-win64.zip` 并自动在干净临时目录 `--smoke`；随后人工解压到含中文与空格的路径复验 `--version`/`--smoke` exit 0；SHA256 见 `dist/SHA256SUMS.txt` / `docs/RELEASE.md` |
| GUI 启动 | PASS（有限） | v0.1.0 首次验证进程存活、窗口标题“网课助手”、Responding=True；v0.2.0 界面代码仅恢复 v0.1.0 `app.rs`（未改 UI 逻辑），核心 API 兼容编译通过。**未做人工界面点击/截图验收** |
| CI | 待推送后确认 | workflow 已加入，需 push 后在 GitHub Actions 观察 windows-latest 运行结果 |

## 3. 未验证项 / 残留风险（非阻断，请知悉）

1. **真实平台线上行为未由维护者复跑**：#1/#2 的真实账号证据来自 issue 提报者与 PR #4 描述（7/7 学习通课程 load OK；雨课堂 ecut 30 视频拿到 mvhd 时长）；本仓库 CI 与本次验收全部使用 mock/离线数据，无法保证平台后续改版仍可用。
2. **雨课堂学校域“完成确认”**：当部署没有可用进度查询接口时（如 ecut 返回 `SYSTEM USER NOT FOUND`），本版本能按 mvhd/估算时长播完并发送全部心跳，但无法确认平台是否计完成——任务会显示“已跳过”并提示到网页端核对，**不会自动标记完成**；本地进度可能下次重播（因无法验证完成）。这是诚实取舍，不是静默失败。
3. **时长估算**：非 faststart 的 mp4（moov 在文件尾部）无法从 1MiB Range 得到时长，会退化到 `size/100000` 估算（可能偏差较大）或 900s 兜底；可能多播或少播，完成仍以心跳/平台为准（若进度接口不可用则进入第 2 条）。
4. **学习通 9010、智慧树易盾 -12、雨课堂异常检测**：均不绕过，按可读错误停止/等待；雨课堂限流自动重试最多 3 次。
5. **多 run 并存**：支持不同账号各自点开始形成多个 EngineHandle（同一账号重复启动被拦）。同一进程内共享 `ProgressStore`（按 progress.json 路径注册）避免整文件覆盖；**同时只支持单个 GUI 进程/单个 headless 进程**，两个独立进程同时写同一数据目录仍可能互相覆盖进度（未实现跨进程文件锁）。
6. **UI 交互回归**：仅编译/启动冒烟，没有自动点击测试；首次使用建议先走一遍添加账号→加载章节→开始短视频。
7. **示例**：`cx_check`/`ykt_check` 为手工排障工具，运行会访问真实平台，需自行提供配置；CI 只保证编译。

## 4. 结论

- 37/37 自动化测试通过；release 静态 CRT 构建成功；exe 仅依赖 Windows 系统 DLL；干净目录/中文空格路径 zip 解压 smoke 通过。
- 合并并修正了 PR #4，实现 issue #3 的 run 级账号会话，补齐了 CI、变更日志、回归测试与文档。
- **可交付**：`dist/wangke-helper-v0.2.0-win64.zip`；建议真实账号使用时先在网页确认结果，尤其雨课堂学校域部署的完成状态。
