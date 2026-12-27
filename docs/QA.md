# QA 验收报告（v0.1.0）

> 验收日期：2026-12-27 / 2026-12-28（Asia/Shanghai）
> 环境：Windows（本机），rustc/cargo 1.100.1 stable-x86_64-pc-windows-msvc；未使用任何真实学习平台账号。
> 结论：**本地自动化与发布验收 PASS**；真实平台因无账号未做线上联调，相关风险与限制见文末。

## 1. 自动化测试

命令（仓库根目录）：

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo test --workspace -j 2
```

结果：全部通过（`0 failed`）。

| 测试二进制 | 数量 | 结果 | 覆盖内容 |
|---|---:|---|---|
| `wk-core` 单元测试 | 21 | PASS | Cookie 解析/合并/脱敏、配置损坏恢复与未知字段保留、进度读写/断点、设置夹取、活跃时段跨午夜、URL 覆盖、学习通 enc/ mArg/隐藏域、雨课堂心跳事件字段/域名/限流解析、智慧树 AES 确定性/EV 编码/watchPoint、空运行完成 |
| `chaoxing_mock.rs` | 2 | PASS | 登录检测→课程列表→章节/任务解析；完整播放心跳（isdrag 3→2→4、enc、otherInfo、时间单调、真实时钟等待）；引擎端到端 completed=1；进度落盘；二次运行本地已完成跳过 |
| `yuketang_mock.rs` | 2 | PASS | 缺 sessionid 立即 AuthExpired；登录检测→新版课程列表→班级/章节/leaf_info/进度→心跳批次（字段/classroom-id/CSRF）→平台 completed→引擎 completed=1 |
| `zhihuishu_mock.rs` | 1 | PASS | HOME/VIDEO 两套 AES-128-CBC 表单（mock 解密验证明文与参数）；EV 编码可逆解码核对 10 项；prelearningNote token；上报后状态更新 watchState=1；引擎 completed=1 |
| **合计** | **26** | **PASS** | 三个平台均走「mock 服务在 127.0.0.1 随机端口 → 真实适配器 → Engine → 持久化」 |

说明：mock 测试用 `settings.heartbeat_interval_secs = Some(1)` 与短时长（2 秒）视频加速，但请求字段语义、时间戳递增、批量/节拍顺序与生产一致；生产默认分别为学习通 60s、雨课堂 5s（6 拍/批）、智慧树 300s 主上报（最小间隔 60s）。`request_gap_ms=0` 只用于测试。

## 2. 发布二进制验收

| 项目 | 结果 | 证据 |
|---|---|---|
| release 构建 | PASS | `cargo build --release -p wk-app`（RUSTFLAGS `-C target-feature=+crt-static`，`-j 2`）；产物 `target/release/wangke.exe` 8,728,064 字节（SHA256 见 `dist/SHA256SUMS.txt`） |
| PE 架构 | PASS | x64 (`Machine=0x8664`)，`python qa/pe_imports.py target/release/wangke.exe` |
| PE 导入表 | PASS | 仅 Windows 系统 DLL：ADVAPI32/GDI32/KERNEL32/OPENGL32/USER32/api-ms-win-core-synch-l1-2-0/bcrypt/bcryptprimitives/crypt32/dwmapi/imm32/ntdll/ole32/oleaut32/secur32/shell32/shlwapi/uxtheme/ws2_32；**无 VCRUNTIME/MSVCP/ucrtbase/api-ms-win-crt 依赖（静态 CRT 生效）** |
| 干净目录 `--version` | PASS | 仅复制 `wangke.exe` 到空目录、切换 CWD 到用户目录后运行，输出 `wangke 0.1.0` |
| 干净目录 `--smoke` | PASS | 同一目录运行退出码 0，输出 `status: ok`；在 exe 旁生成 `config.json`（并创建 data/logs 目录），不依赖 CWD |
| 首次配置默认值 | PASS | config.json 含空 accounts 与默认 settings（speed=1.0, daily_limit_minutes=0, max_concurrency=2, request_gap_ms=500, theme=dark） |
| `--headless` 无账号 | PASS | 退出码 2，提示“没有匹配的账号可运行（配置中共 0 个账号）” |
| `--headless` 网络失败路径 | PASS | 配置指向不可达 `http://127.0.0.1:9` 的离线错误测试账号：输出 `[ERROR] … 无法连接服务器`、`accounts_failed=1`，退出码 1，不崩溃不误报成功 |
| GUI 启动（干净目录） | PASS（有限） | 从只含 exe 的目录启动，进程存活，`MainWindowTitle=网课助手`、`Responding=True`；由自动化环境启动时窗口初始为最小化，已用 `ShowWindow(SW_RESTORE)` 恢复。**未完成人工界面点击/截图验收**（桌面自动化被用户中断），界面功能靠编译期类型检查 + 逻辑代码审查，不宣称已做完整 UI 交互验收 |
| 发布 zip | PASS | `dist/wangke-helper-v0.1.0-win64.zip`（约 3.87 MB）由 `build.ps1` 生成；已用 `Expand-Archive` 解压到含中文与空格的路径 `target\qa-unzip-中文 路径`，文件清单 8 项齐全，`wangke.exe --version`/`--smoke` 从其他 CWD 运行均成功（exit 0） |

## 3. 验收矩阵（按能力）

| 能力 | 学习通 | 智慧树共享课 | 雨课堂 | 备注 |
|---|---|---|---|---|
| Cookie 登录检测 | PASS（mock） | PASS（mock） | PASS（mock，含缺少 cookie 负例） | 真实 Cookie 需按文档复制 |
| 缺少关键 Cookie 的明确报错 | 单元/代码路径（AuthExpired） | CASLOGC 缺失报错（代码路径） | PASS（有测试） | 未逐一 mock 所有缺失组合 |
| 课程列表 + 旧/新接口回退 | PASS（mock 卡片页） | PASS（mock code=200） | PASS（mock 新版；旧版仅实现未单测） | 平台改版风险中等 |
| 章节/视频任务解析 | PASS | PASS | PASS | 仅视频任务进入自动播放 |
| 心跳/加密/签名 | PASS（enc 被 mock 校验） | PASS（AES 解密 + EV 解码校验） | PASS（字段、批次、头校验） | 生产节拍按真实；mock 用短时长 |
| 平台完成判据 | `isPassed=true` | 再查 `watchState=1` | `completed=1` 或 `rate>0.95` 轮询 | 非 200 即成功 |
| 本地进度持久化/二次运行跳过 | PASS | PASS（保存完成） | PASS（保存完成） | 智慧树二次跳过依赖服务端 watchState，mock 中已验证状态更新 |
| 每日上限 / 活跃时段 / 并发 | 单元测试 + 引擎逻辑 | 同左 | 同左 | 未做端到端真实时间等待上限测试（单元覆盖时间窗口/限额计算） |
| 取消/停止 | 引擎 CancelToken + 适配器可中断睡眠/循环 | 同左 | 同左 | 停止时当前网络请求完成后退出，未单测每个 adapter 的取消时序 |
| UI 交互（点击添加、滚动、弹窗、表单） | 编译通过 + 窗口启动 | — | — | **未做人工点击验收**，这是本版本最大 QA 缺口，非阻断但需使用者反馈 |

## 4. 残留风险与未验证项（非阻断）

1. **无真实账号线上联调**：所有端点/字段来自 2026 年公开上游实现与 fixture；平台随时可能改版或增加风控。首次真实使用若报“接口或页面结构已变化”，请按 `docs/PLATFORM-NOTES.md` 检查对应请求。
2. **智慧树只覆盖共享课**：AI 智慧课、hike 校内课、polymas 课不出现、不处理；共享课弹题依赖平台接口返回正确选项标记，若该接口收紧则弹题可能无法提交（会继续观看并记录日志，最终由服务端状态决定是否完成）。
3. **学习通 9010 风控 / 智慧树易盾 -12 / 雨课堂限流/异常检测**：均不绕过，遇到后停止或等待并给出可读错误；雨课堂限流有自动等待重试（最多 3 次），其余需人工。
4. **合法性与平台规则**：自动化可能违反学校/平台规定；仅用于自己的账号与学习辅助，风险使用者自负。本工具不包含考试或章节测验代答（共享课视频弹题除外）。
5. **UI 仅冒烟启动**：因桌面自动化中断，未完成视觉/交互回归；建议首次使用先走一遍「添加账号 → 加载章节 → 开始播放」最小路径。
6. **Mock 与真实时钟差异**：mock 用 1 秒心跳覆盖/2 秒视频；生产真实 300s/60s 的长等待和平台异步复核未在线验证。雨课堂首批心跳时间戳回填策略照搬 hotwords123 已在真实环境使用的实现，但本机未实测。

## 5. 结论

- 代码质量门槛：`cargo test --workspace` 全绿；release 静态 CRT 构建成功；exe 无第三方运行时 DLL 依赖；干净目录 `--smoke` 与 `--headless` 基本路径通过。
- **可交付**：Windows x64 绿色 zip（解压双击即可打开界面，配置/进度/日志生成在 exe 旁）。
- 上线前建议：用自己的一个真实账号逐平台做 1 个短视频的人工验收，并先备份/删除测试 `config.json`。
