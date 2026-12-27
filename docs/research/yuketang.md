# 雨课堂（yuketang.cn）协议取证摘要

> 实现见 `crates/wk-core/src/platform/yuketang.rs`，详细端点表见 `docs/PLATFORM-NOTES.md`。fixture 在 `docs/research/fixtures/yuketang/`（20 个脱敏/合成样例），上游快照索引见 `upstream/yuketang/_sources.md`。

## 主要来源

- `hotwords123/yuketang-auto-study`（2026 维护）：`yuketang_video/api.py` 给出从 `user_info`、`classrooms/{id}`、`course/chapter`、`leaf_info`、`get_video_watch_progress` 到批量 `/video-log/heartbeat/` 的完整可运行实现（含 `Heartbeat.make_all` 的 6 拍/批、5 秒间隔、倍速 `sp`、随机 `pg` 后缀、时间戳节奏）。这是主参考。
- `thuhollow2/yuketang`（2026-10）：新版课程列表 `/v2/api/web/courses/list?identity=2`、头部 `classroom-id`/`csrf`/`xtbz`，以及学校子域 `domain` 用法；`yuketang.py` 含媒体心跳字段与 `X-CSRFToken` 构造。
- `MuWinds/yuketangHelperBUU`、`Cat1007/yuketangHelperSCUTLite`、`heyblackC/yuketangHelper`：旧版 `/mooc-api/v1/lms/user/user-courses/` 课程列表、`product_list` 字段、进度与心跳的旧字段（`loadeddata` 等）对照。
- `RytterMohn/XDU-Course-Pass`：网页端抓包字段（`www.yuketang.cn`）、`www.yuketang.cn/pc/web_login` 扫码登录流程；未纳入本客户端。
- `850552586/ykt_lesson`、`LetMeFly666/YuketangAutoPlayer`、`f2quantum/AutoYuketangforHIT`：页面 URL 形态与学校子域差异（`gsscut.yuketang.cn`、`changjiang.yuketang.cn` 等）。

## 关键事实

1. **域与 Cookie**：雨课堂是学校子域部署，常见 `pro.yuketang.cn`（主站）与 `xxx.yuketang.cn`（学校）。Cookie 关键项：`sessionid`（缺了直接 401002 "Cookie has no sessionid"）、`csrftoken`（→ 请求头 `X-CSRFToken`）、`uv_id`/`university_id`（→ `university-id`/`uv-id` 头）。界面可选学校域名，默认 `pro.yuketang.cn`。
2. **纯 HTTP 可行**：无动态 JS 签名。`GET /v/course_meta/user_info` 检测会话；`GET /v2/api/web/courses/list?identity=2` 新版课程列表；旧版 `GET /mooc-api/v1/lms/user/user-courses/` 需要 `uv_id`。课程需要 `GET /v2/api/web/classrooms/{id}?role=5` 拿 `course_sign/uv_id`，再 `GET /mooc-api/v1/lms/learn/course/chapter?...` 拿章节树；视频叶子 `leaf_type==0`。
3. **视频信息与进度**：`GET /mooc-api/v1/lms/learn/leaf_info/{classroom}/{leaf}/` 给 `user_id/course_id/sku_id/ccid/duration/playurl`；`GET /video-log/get_video_watch_progress/?cid&user_id&classroom_id&video_type=video&vtype=rate&video_id&snapshot=1&term=latest&uv_id` → `data[video_id].{rate,watch_length,completed,video_length,last_point}`。
4. **心跳**：`POST /video-log/heartbeat/` body `{"heart_data":[...]}`。每项字段：`i`(间隔秒，默认5)、`et`("heartbeat"/"ratechange")、`p`="web"、`n`=媒体 host、`lob`="ykt"、`cp`(进度秒)、`fp/tp`=0、`sp`(倍速)、`ts`(毫秒字符串)、`u`(user_id)、`uip`=""、`c`(course_id)、`v`(video_id)、`skuid`、`classroomid`、`cc`(ccid)、`d`(时长)、`pg="{video_id}_{4位随机}"`、`sq`(递增序号)、`t`="video"、`cards_id`=0、`slide`=0、`v_url`=""。
5. **节奏与判据**：上游成功实现以 5 秒一拍、每批最多 6 拍发送，首批时间戳回填到当前时间之前（now-25/30s），之后每批等到最后时间戳再发；倍速 ≠1 时首批带一条 `et="ratechange", cp=0`。进度到 `duration` 后查询进度接口，`completed==1`（或上游旧实现接受的 `rate>0.95`）视为完成。本项目按真实节奏实现，完成轮询最多 4 次。
6. **错误响应**：`{success:false,errmsg}`；限流 `{"message":"Expected available in 15 second."}` 需等待后重发；`anomaly detected: heartbeat timing invalid` 为异常判定；`401002 Cookie has no sessionid` 为登录失效。fixture 已覆盖这些样例。
7. **未实现**：课件/讨论/作业/考试、扫码登录、AI 答题。学校部署差异导致的字段差异需以实际 Network 抓包为准。

## 不确定项

- `www.yuketang.cn`、`pro.yuketang.cn` 与学校子域（如 `changjiang.yuketang.cn`、`gsscut.yuketang.cn`）的可用接口集合可能不同。实现先试新版 `courses/list`，为空/失败回退旧 `user-courses`；若真实账号两者都失败，优先核对学校域名与 Cookie 是否配套。
- 课程列表响应字段在不同部署下可能是 `name` 或 `course_name`；`classroom_id` 也可能是数字或字符串，已做兼容。`course_sign` 缺失时回退到课程列表 extra；若仍缺失会返回 ApiChanged 且提示。
- 新版 `cards_id/slide/v_url` 字段与旧版差异见 fixture；实现统一发送这些字段（与 hotwords 新版一致）。旧版服务器若拒绝，需要按旧版字段裁剪（当前未在真实旧部署验证）。
