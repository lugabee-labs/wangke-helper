# 平台协议实现说明（PLATFORM-NOTES）

> 对应代码：`crates/wk-core/src/platform/{chaoxing,zhihuishu,yuketang}.rs`。
> 取证材料与脱敏 fixture 在 `docs/research/`，上游来源索引见 `docs/research/upstream/*/_sources.md`。
> **自动化验收仅用本地 mock 回放；v0.2.0 的 #1/#2 修复来自真实账号反馈与 PR #4 的实测记录（见 GitHub issue #1/#2），维护者本人未再复跑真实账号。** 平台改版时以下端点/字段是首先要检查的地方。

## v0.2.0 关键变更（覆盖以下旧描述）

- **HTTP 层（`http.rs`）**：
  - 手工逐跳跟重定向（`redirect::Policy::none()` + 循环）：每一跳先合并 `Set-Cookie` 到本账号 `CookieJar` 再发下一跳；只有 301/302/303/307/308 且带 `Location` 才跟；301/302/303（HEAD 除外）转 GET 丢 body，307/308 保留方法与 body；300/304/305/306 原样返回；Location 按当前 URL 解析并继续走 `base_url` 测试覆盖；最多 12 跳，超过返回明确 `Network` 错误。
  - 响应体保留原始 `bytes`；`text` 按 `Content-Type` charset 解码（`encoding_rs`，支持 GBK/GB18030，缺省 UTF-8 替换非法字节、去 UTF-8 BOM）。
  - `HttpClient::get_public_limited(url, headers, max_bytes)`：用于 CDN mp4 探测，**不发送 Cookie** 且最多读 `max_bytes`（即便 CDN 忽略 Range 返回整片也不会拉进内存/泄露 sessionid）。
- **账号级会话（#3，`AccountSession`）**：适配器 trait 改为显式接收 `&HttpClient`（适配器无状态）；`AccountSession::new(account, settings)` 持有账号的 `HttpClient`（含 CookieJar）+ 配置快照，`check_session → list_courses → load_course → watch_video` 全程共享同一 jar，run 结束即弃且不写回 `config.json`。引擎每个账号一个 `AccountSession`；GUI 的 `probe_account`/`fetch_courses`/`fetch_course` 仍是一次性会话包装。
- **雨课堂学校域（#2，`yuketang.rs`）**：
  - `check_session` 昵称按 `nickname → name → realname` 取第一个 trim 后非空；
  - `list_courses` 课程名优先内嵌 `course.name`，回退外层 `name`/`course_name`；
  - `load_course` 时长来源依次：API `duration`/进度 `video_length` → `playurl` 或已有 `media_url` 的 mp4 `Range` 探测（严格 ISO BMFF `moov/mvhd` box 解析，支持 v0/v1；只对路径 `.mp4` 的 URL；最多读 1MiB）→ `media.size / 100000`（clamp 60–7200s，context `duration_source=size_estimate`）→ 900s 兜底（`duration_source=fallback`）。context 写入 `duration_source` 与 `duration_estimated=1`，任务 detail 标注“估算时长”；
  - `watch_video` 同样可做 mp4 探测/900s 兜底，绝不因时长未知直接 `Err` 中断整门课；进度查询封装为 `ProgressLookup::{Entry, Empty, Unavailable}`：遇到 `SYSTEM USER NOT FOUND / error_code=40000`、无 `code/data`、HTTP 4xx 等非鉴权错误视为该部署不提供进度查询——开始用本地 `start_secs` 续播，发完心跳后返回 `paused=true`（引擎记为 skipped 不计失败），消息明确写“进度查询接口不可用，无法自动确认完成，请在雨课堂网页端核对”，**不伪造 completed**；`media=null` 时在 `load_course` 阶段就落到 900s 兜底并标注估算。
- **已移除**：PR 中的 `WK_DBG` 调试输出、硬编码个人路径/课程 ID 的示例；`examples/cx_check.rs`/`ykt_check.rs` 改用 `AccountSession` 与命令行/环境变量配置（`WANKE_CONFIG`/`WANKE_ACCOUNT`/`WANKE_COURSE`/`WANKE_LIMIT`）。

## 学习通（超星）— `chaoxing.rs`

参考实现：`tzg-nz/ChaoxingAuto` 的 `tzg_chaoxing.py`（2026 版）、`Samueli924/chaoxing` 的 `api/base.py`（2026-10 快照）、`ocsjs/ocsjs`（2025 协议对照）。

| 功能 | 请求 | 实现 |
|---|---|---|
| Cookie → 用户编号 | `_uid`（或 `UID`）Cookie | `require_uid` |
| 登录检测 / 课程入口 | `GET https://i.chaoxing.com/base?t=<ms>` | `check_session`、`list_courses`；解析 `[name="课程"]` / `[name="教务课程"]` 的 `dataurl`，提取 `span.zt_u_name` |
| 课程列表 | `GET <dataurl>` 取隐藏域 → `POST https://mooc2-ans.chaoxing.com/mooc2-ans/visit/courselistdata`（courseType/courseFolderId/query/pageHeader/single/superstarClass/isFirefly/fid） | `list_courses`；解析 `#stuNormalCourseListDiv > div .course-info .inlineBlock a`，并兜底扫描同时带 `courseid`+`clazzid` 的链接 |
| 课程入口 → 动态参数 | `GET <entry_url>`（跟随重定向） | `load_course`；从隐藏域与重定向 URL 取 `courseid/clazzid/cpi/enc/heardut/t/openc` |
| 章节树 | `GET https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/studentcourse?courseid&clazzid&cpi&ut&t&stuenc` | 解析 `div.chapter_item[id^="cur"]` 的 `clicktitle`、`input.knowledgeJobCount`、`.icon_yiwanc`；待完成数为 0 的章节不拉卡片 |
| 章节任务卡片 | `GET https://mooc1.chaoxing.com/mycourse/studentstudy?...` → `GET https://mooc1.chaoxing.com/mooc-ans/knowledge/cards?...&num=0..` | 按括号平衡截取 `mArg = {...}`；`defaults`：clazzId/userid/courseid/knowledgeid/fid/reportUrl；`attachments` 取 jobid/objectId/attDuration/otherInfo/jtoken/attDurationEnc/videoFaceCaptureEnc/isPassed/type/property |
| 视频状态 | `GET https://mooc1.chaoxing.com/ananas/status/{objectId}?k={fid}&flag=normal&ro=0&_dc=<ms>` | 取 `dtoken` 与服务端 `playTime`（毫秒）。`fid` 优先取 mArg defaults.fid |
| 心跳上报 | `GET {defaults.reportUrl}/{dtoken}?clazzId&playingTime&duration&clipTime=0_{duration}&objectId&otherInfo&courseId&jobid&userid&isdrag&view=pc&enc&rt=0.9&videoFaceCaptureEnc&dtype=Video&_t&attDuration&attDurationEnc&courseEngineInfo=false` | `log_at` 闭包；`otherInfo` 只取 `&` 前第一段且原样输出，其余参数百分号编码 |
| enc 签名 | `md5("[clazzId][userid][jobid][objectId][playingTime*1000][d_yHJ!$pdA~5][duration*1000][0_duration]")` | 与 `tzg_chaoxing.py::__make_enc` 和 `samuel_base.py::get_enc` 完全一致（单测覆盖拼接格式） |
| 心跳节奏 | `isdrag=3` 起点 → 每 60 秒 `isdrag=2` → `isdrag=4` 结束；`playingTime` 跟随真实时钟×倍速，默认 1× | 单测用 `heartbeat_interval_secs=1` 加速但保持请求字段语义一致 |
| 完成判据 | 结束上报响应 `isPassed === true`（兼容 `"true"`/`1`） | 不把 HTTP 200 当成功；`isdrag=4` 后仍为 false 则返回失败结果，由界面显示平台消息 |
| 非视频任务 | `type=document` / `workid` / 其他 | 仅展示 kind=Document/Quiz/Other，不自动完成 |

已知限制与风险：
- 9010 风控：`studentstudy/cards` 或心跳返回 202 / 含 `9010` / `processVerify` 时返回 `CaptchaRequired`，不自动过码。
- 文档任务点（`job/document`）与测验/考试不实现。
- `mArg` 解析依赖页面内 `mArg = {...}` 的写法；若新版页面改为异步接口，会报 `ApiChanged`。
- 课程列表有两代页面（旧 mooc2-ans 隐藏域、新 vue URL 参数），已按 tzg 的实现同时兼容；首次真实使用如卡在课程入口，请优先检查这里。
- 2026 调研提到服务端会按心跳的真实时间间隔异步复核，快进/秒速刷可能被回滚；本实现严格按真实时钟与 60s 节拍，默认 1×，请勿依赖超倍速。

## 智慧树（知到）共享课 — `zhihuishu.rs`

参考实现：`eplayn/zhihuishu-toolkit`（2026-09 实测文档 `docs/04-共享课-视频与加密协议.md`、`internal/_共享课_视频.py`）、`yhgeo/fuckZHS`、`Bao-qing/zhihuishu` 交叉核对。协议摘要在 `docs/research/zhihuishu.md`。

| 功能 | 请求 | 实现 |
|---|---|---|
| 身份 | Cookie `CASLOGC`（URL 编码 JSON）→ `uuid`（`sdsew` 末项 `uuid+"zhs"`）、`userId`、`realName` | `zhs_identity`（最多两次 percent-decode） |
| 课程列表 | `POST https://onlineservice-api.zhihuishu.com/gateway/t/v1/student/course/share/queryShareCourseInfo`；表单 `secretStr=AES(json)&date=<ms>`；HOME_KEY=`7q9oko0vqb3la20r`，IV=`1g3qqdh4jvbskb9x`；明文 `{status:0,pageNo,pageSize:50,date}` | `zhs_home_post`；响应 `code==200`；`result.courseOpenDtos[]` 取 `recruitAndCourseId`（或 `secret`）作为 RAC |
| 课程/视频树 | `POST https://studyservice-api.zhihuishu.com/gateway/t/v1/learning/queryCourse`、`/learning/videolist`；表单 `secretStr&dateFormate`；VIDEO_KEY=`azp53h0kft7qi78q` | `zhs_study_post`；明文 `{recruitAndCourseId,dateFormate}`；解析 `videoChapterDtos[].videoLessons[]` 与 `videoSmallLessons[]`/直接 `videoId` |
| 学习状态 | `POST /gateway/t/v1/learning/queryStuyInfo`（拼写 Stuy） | `zhs_get_state`；`data.lv[smallLessonId]` 或 `data.lesson[lessonId]` → `watchState`、`studyTotalTime` |
| 上报令牌 | `POST /gateway/t/v1/learning/prelearningNote` | `{ccCourseId,chapterId,isApply:1,lessonId,lessonVideoId,recruitId,videoId}` → `data.studiedLessonDto.id` |
| 主进度上报 | `POST /gateway/t/v1/learning/saveDatabaseIntervalTimeV2` | `{ewssw, sdsew, zwsds(base64(token)), courseId}`；`sdsew` 用 EV_KEY `zzpttjd` 逐字符 XOR→小写十六进制（每字符2位）；`ewssw` watchPoint `"0,1,<floor(study/5)+2>,..."` |
| `sdsew` 10 项 | `[recruitId, lessonId, smallLessonId, videoId, chapterId, studyStatus, round(playTimes), round(totalStudyTime), round(position), uuid+"zhs"]` | `zhs_report`（与上游 `ev=[...]` 一致） |
| 心跳节奏 | 前端：watchPoint 每 ~1.99s、时长每 ~4.99s 加 `5×speed`、主上报每 300s、最小间隔 60s；完成阈值 `watchState=1` 约 81% | 自适应循环：`speed=min(设置倍速,1.8)`；目标学习时长 `ceil(videoSec*0.82)`（≥81% 阈值）；每 300s 上报一次，到点不足 min_gap 自动等待后补报；测试/排障可通过设置覆盖间隔 |
| 完成判据 | 再查 `queryStuyInfo`，`watchState===1`（`1`/`true`） | 轮询最多 4 次；不上报成功即宣告完成 |
| 弹题 | `popupAnswer/loadVideoPointerInfo` → `lessonPopupExam` → `saveLessonPopupExamSaveAnswer` | 到 `timeSec` 时读取 `questionOptions[].result=="1"` 拼答案提交；失败非鉴权类不阻断观看；空点位也正常。若平台不再返回正确标记，弹题可能无法提交（不会伪造答案） |
| 错误码 | `403` 登录过期；`-12` 易盾验证码；`-10` 多开；`-9` 学习时间结束 | `403`→AuthExpired；`-12`→CaptchaRequired；`-10/-9`→AccountBlocked（中止该账号剩余任务） |

已知限制：
- 仅共享课；新形态 AI 智慧课（kg-ai-run 动态密钥/RSA）、校内 hike 课（MD5 签名 `/hike/...`）、polymas 翻转课未实现，也不在列表中展示。
- 易盾滑块 `-12` 无法纯协议通过，只能人工在浏览器完成验证。
- 主上报间隔 300s / 最小间隔 60s 来自 2026-09 实测上游；若平台调整，表现可能是进度上报成功但 `watchState` 迟迟不变。
- 测试用 `heartbeat_interval_secs` 覆盖只改变上报频率与加速，不改变 `sdsew` 语义。

## 雨课堂 — `yuketang.rs`

参考实现：`hotwords123/yuketang-auto-study`（2026，`yuketang_video/api.py`）、`thuhollow2/yuketang`、`MuWinds/yuketangHelperBUU`、`RytterMohn/XDU-Course-Pass`、`Cat1007/yuketangHelperSCUTLite`、`850552586/ykt_lesson`。fixture 见 `docs/research/fixtures/yuketang/`（20 个）。

| 功能 | 请求 | 实现 |
|---|---|---|
| 域名 | 默认 `pro.yuketang.cn`；`school_domain` 可填学校子域或 `https://xxx.yuketang.cn/`（自动去协议/路径） | `ykt_domain` |
| 请求头 | `Xt-Agent: web`、`X-Client: web`、`xtbz: ykt`，`classroom-id`，`X-CSRFToken`←Cookie `csrftoken`，`university-id`/`uv-id`←对应 Cookie | `ykt_headers` |
| Cookie 必需 | `sessionid`（缺少直接 AuthExpired）；`csrftoken`、`uv_id`/`university_id` 用于头 | `require_ykt_cookie` |
| 登录检测 | `GET https://<domain>/v/course_meta/user_info` → `success=true`，`data.user_profile.{user_id,nickname}` | `check_session` |
| 课程列表（新） | `GET /v2/api/web/courses/list?identity=2` → `data.list[].{name,classroom_id}` | `list_courses` |
| 课程列表（旧，兜底） | `GET /mooc-api/v1/lms/user/user-courses/?status=1&page=1&no_page=1&term=latest&uv_id=<uv_id>` → `data.product_list[]` | 新版无数据/不可用时回退 |
| 班级信息 | `GET /v2/api/web/classrooms/{classroom_id}?role=5` → `course_name,name,teacher_name,course_sign,uv_id` | `load_course` |
| 章节目录 | `GET /mooc-api/v1/lms/learn/course/chapter?cid&term=latest&uv_id&sign&classroom_id` → `data.course_chapter[].section_leaf_list[]`（`leaf_list` 可嵌套） | 只取 `leaf_type==0` 的视频叶子 |
| 视频信息 | `GET /mooc-api/v1/lms/learn/leaf_info/{classroom_id}/{leaf_id}/` → `user_id,course_id,classroom_id,sku_id,content_info.media.{ccid,duration,playurl}` | `load_course`；缺 playurl 时调 `GET /api/open/audiovideo/playurl?video_id={ccid}&provider=cc&file_type=1&is_single=0&domain=...` 取 sources 首个 URL 的 host |
| 视频进度 | `GET /video-log/get_video_watch_progress/?cid&user_id&classroom_id&video_type=video&vtype=rate&video_id&snapshot=1&term=latest&uv_id` → `data[video_id].{rate,watch_length,completed,video_length,last_point}` | 起播续播点取 `last_point`（回退 `watch_length`）；回报核查取 `completed`/`rate` |
| 心跳 | `POST /video-log/heartbeat/`，body `{"heart_data":[{...}]}` | 每拍默认 i=5s、`sp=settings.speed`(1–2)，`cp` 为播放秒进度；字段 `i,et,p,n,lob,cp,fp,tp,sp,ts,u,uip,c,v,skuid,classroomid,cc,d,pg,sq,t,cards_id,slide,v_url`；`n` 取 media URL host，`cc=ccid`，`d` 秒，`pg="{video_id}_{4位随机}"`，`sq` 全局递增 |
| 批量节拍 | 默认每批最多 6 拍；首批时间戳从 `now-(事件数-1)*5s` 到 `now` 立即发送（与 hotwords 的 `time.time()-30` 等价），后续批次等到该批最后时间戳再发；倍速≠1 时首批带一条 `et=ratechange, cp=0` | 测试覆盖 `heartbeat_interval_secs=1` 时改用每批 2 拍、间隔 1s 加速 |
| 限流 | 响应/429 出现 `Expected available in N second` | 解析 N，等待 N+0.5s 后重发同批，最多 3 次；仍失败返回 RateLimited |
| 完成判据 | 心跳发至 `duration` 后轮询 `get_video_watch_progress`：`completed==1` 或 `rate>0.95` 才成功，最多 4 次 | `watch_video` 末尾；否则返回非完成消息 |
| 异常 | `{success:false,errmsg}`、`message` 含 anomaly、`errcode` 非 0、401/403/10053 等 | `classify_ykt` / `handle_ykt_response` / `ykt_send_heartbeats` 分类为 AuthExpired/RateLimited/Api |

已知限制：
- 不同学校部署（学校子域）接口可能略异；若课程列表为空或 401，优先确认域名/Cookie 配套并以浏览器 Network 里的真实路径为准。
- 仅视频任务；旧接口返回的章节字段（如 `leaf_type` 为字符串）未全部做兼容，若平台返回结构变化报 `ApiChanged`/`Api`。
- 不实现课件（WS view_record）、讨论、作业、考试。
- 平台若未来要求额外签名/设备指纹，本实现会在心跳返回 success:false 或 anomaly 时失败并提示。
