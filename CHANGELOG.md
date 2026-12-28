# Changelog

## v0.2.0 — 2026-12-28

### 修复

- **学习通课程入口跳转链丢 Cookie（#1）**：改为手工逐跳跟重定向，每一跳的 `Set-Cookie` 先合并进账号 CookieJar 再发下一跳；修复真实账号 `check_session`/课程列表正常但 `load_course` 7/7 被弹回 passport2 的问题。
- **雨课堂学校域部署（#2）**：
  - 课程名优先取 `course.name`，回退外层 `name`/`course_name`；
  - 昵称按 `nickname → name → realname` 取第一个非空字符串；
  - 视频时长三级兜底：真实 API duration → mp4 `moov/mvhd` Range 探测（严格 ISO BMFF box 解析，支持 v0/v1）→ `media.size / 100000` 估算（clamp 60–7200s）→ 900s 兜底；`load_course` 与 `watch_video` 都不再因时长未知硬错中断整门课；
  - 该部署无进度查询接口（如 `SYSTEM USER NOT FOUND / error_code=40000`）时，不再把整门课判死或伪装完成：发完心跳后返回 paused，任务状态为“已跳过”并给出可读说明，提示到雨课堂网页端核对。

### 改进

- **账号级 run 会话（#3）**：新增 `AccountSession`，一次账号 run 内 `check_session → list_courses → load_course → watch_video` 共享同一个 `HttpClient`/CookieJar，跨调用累积服务端下发的 Cookie（route、会话刷新、反爬票据），run 结束即弃且不写回 `config.json`；不同账号仍各自独立。适配器 trait 改为显式接收 `&HttpClient`，无状态、可多账号复用。
- **HTTP 层**：重定向按浏览器语义处理（仅 301/302/303/307/308；301/302/303 转 GET 丢 body，307/308 保留方法与 body；300/304/305/306 原样返回；Location 支持相对/协议相对/绝对地址；超过 12 跳报明确错误）；响应体按 `Content-Type` charset 解码（支持 GBK/GB18030）；新增 `get_public_limited` 供 CDN 媒体探测——不带账号 Cookie、最多读 1 MiB，CDN 忽略 Range 也不会拉整片或泄露 `sessionid`。
- **示例**：`cx_check` / `ykt_check` 改为读取命令行或 `WANKE_CONFIG` 指定的配置，支持 `WANKE_ACCOUNT`/`WANKE_COURSE`/`WANKE_LIMIT`，移除硬编码路径、固定课程 ID 与 Cookie 输出；使用 `AccountSession`。
- **测试**：新增 HTTP 重定向/Cookie 连续性/方法规则/循环/限制读取测试，跨调用 Set-Cookie 持久化、雨课堂学校域 mvhd 探测与无进度接口路径、media=null 兜底、mp4 解析边界等回归测试；全部离线 mock，不依赖真实账号。
- **多 run 并存（#5 / PR #6）**：合并 `engines: Vec<EngineHandle>` 骨架并补齐两个缺口——
  - `wk-core` 的 `ProgressStore` 改为按 `progress.json` 路径进程内共享（`Weak` 注册表）：不同账号各点各的“开始”时多个 run 串行读写同一份进度/每日时长，不再整文件互相覆盖；不同路径（测试/多开隔离）仍独立；
  - GUI 改为**按账号**门控：`running_accounts` 在启动前预留账号 id 防连点重复启动，`RunFinished` 按 `run_id` 兜底释放；当前账号运行时只禁用本账号的开始/勾选，其他账号仍可启动；已有一个 run 时“全部开始”变为“开始其余账号”；追加启动不清空正在运行的任务卡片；删除账号只拦正在运行的账号。
  - PR #4 中未说明的多引擎提交因上述进度覆盖风险在 93f2fe6 曾回退；确认 #5 需求后按上述方式安全恢复。
- **工程**：新增 GitHub Actions Windows CI（测试 + 静态 CRT release 构建 + 干净目录 `--smoke`）；版本号升至 0.2.0。
- 移除 PR #4 中由 `WK_DBG` 环境变量触发的 `jar`/`uid`/`fid` 调试输出，避免生产路径打印 Cookie 元数据。

## v0.1.0 — 2026-12-27

- 首个版本：学习通 / 智慧树共享课 / 雨课堂 视频任务自动播放与心跳上报、Cookie 导入、多账号并发、进度持久化与续播、每日上限/活跃时段/代理、egui 桌面界面、Windows x64 绿色发布包。
