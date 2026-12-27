# 学习通（超星）协议取证摘要

> 完整可运行实现见 `crates/wk-core/src/platform/chaoxing.rs`，端点与参数逐项说明见 `docs/PLATFORM-NOTES.md`。本文件记录取证来源与 fixture 说明，供后续维护者核对。

## 主要来源

- `tzg-nz/ChaoxingAuto`（2026 版 `chaoxing.py`）：登录 AES-CBC 密钥、`studentcourse` 章节树、`knowledge/cards` 的 `mArg`、`ananas/status/{objectId}` → `dtoken`、`multimedia/log/a/...` 心跳、`isdrag 3→2→4`、md5 enc。本地快照：`upstream/chaoxing/tzg-nz-ChaoxingAuto/chaoxing.py`。
- `Samueli924/chaoxing` 的 `api/base.py`（2026-10 快照）：另一套独立的 `video_progress_log`、`get_enc` 与 URL 模板，用于交叉核对 enc 拼接与 `reportUrl` 用法（`upstream/chaoxing/Samueli924-chaoxing/api/base.py`）。
- `yatori-go-core/internal/api/xuexitong/*`、`aggregation/xuexitong/Video.go`、`ocsjs/packages/scripts/src/projects/cx.ts`：登录/课程/章节/视频心跳的 Go/TS 对照实现。
- `D:\脚本项目\学习通自动化调研报告.md` §4–§5 与 `research/real-video.md`：2026 协议变化、isdrag 含义、异步复核、90% 非通过阈值、风控限制。

## 关键事实

1. **纯 HTTP 可行**：Cookie 导入后课程列表、章节、任务点、视频 dtoken、心跳均可直接请求，无需浏览器执行 JS。Cookie 至少需要 `_uid`（或 `UID`），并建议完整复制请求头整行（`_d/uf/vc3/_uid/UID` 等）。
2. **账号密码登录**：网页端用 AES-CBC 固定 key 加密账号密码后 POST `passport2.chaoxing.com/fanyalogin`，但可能遇到验证码/风控；本客户端仅做 Cookie 导入。
3. **课程入口有两代**：旧 mooc2-ans 页面在隐藏域里给 `courseid/clazzid/cpi/enc…`；新版 vue 页面是 JS 壳，需从重定向后的 URL query 取。`i.chaoxing.com/base` 的 `[name="课程"]`（或“教务课程”）`dataurl` 是课程列表页入口。
4. **章节页**：`studentcourse` 的 `div.chapter_item[id^=cur]` 自带 `knowledgeJobCount`（待完成任务点，0 可跳过）与 `icon_yiwanc`；`studentstudy` + `knowledge/cards?num=k` 返回含 `mArg = {...}` 的 HTML；`mArg.defaults` 提供 `clazzId/userid/courseid/knowledgeid/fid/reportUrl`，`attachments[]` 为任务点。
5. **视频心跳**：`GET {reportUrl}/{dtoken}?...`；`otherInfo` 只取 `&` 前第一段并原样拼在 query 中（不能 URL 编码、不能出现重复 courseId），其余参数 URL 编码。`clipTime=0_{duration}`；`playingTime` 单位秒；enc 用毫秒值参与 md5：
   `md5("[clazzId][userid][jobid][objectId][playingTime*1000][d_yHJ!$pdA~5][duration*1000][0_duration]")`。
6. **完成判据**：`isdrag=4` 的响应 `isPassed === true`。服务端按心跳真实间隔异步复核，快进/秒刷会被回滚；脚本与调研都建议 1× 真实时钟、60 秒一拍。本项目不伪造时间。
7. **风控**：2026 版 `studentstudy + cards` 间隔过短会触发 9010 验证码（HTTP 202 或正文含 9010/processVerify）；本项目检测到后返回 CaptchaRequired，不实现 OCR/滑块过码。文档任务点与测验不自动完成。

## Fixture

- `fixtures/chaoxing/`：脱敏的课程列表 HTML、章节树 HTML、cards 的 mArg JSON（含 `defaults/attachments` 字段）与心跳参数样例。集成测试 `crates/wk-core/tests/chaoxing_mock.rs` 用本地 mock 逐字段复现上述流程，并校验 enc、otherInfo、心跳序列与本地跳转已完成任务。

## 不确定项

- 课程入口 `dataurl` 的具体形态随学校部署不同，代码已做绝对/相对 URL 与默认地址兜底；首版真实账号若卡在“课程列表解析为空”，应优先打印该页面 HTML 核对选择器。
- 部分学校使用 `mooc2-ans-vue` 壳页面时隐藏域为空，代码按 tzg 逻辑回退到 URL query；未在本机真实账号验证。
