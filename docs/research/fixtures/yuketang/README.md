# 雨课堂协议脱敏 fixture

> 全部为**按公开源码中的字段名与解析逻辑构造的合成样例**，不是真实账号抓包，也不含真实 Cookie、session、姓名、学校或课程密钥。域名统一用 `*.example.invalid` 或占位数字。抓取日期：2026-12-27。
> 雨课堂存在多代接口：`*_old.json` 是校级/旧版 LMS 风格，`*_new.json` 是 `www/pro.yuketang.cn` 的 v2 风格；两者不是同一环境的两条等价返回。

| 文件 | 对应接口/用途 | 来源依据 |
|---|---|---|
| `course_list_old.json` | `GET /mooc-api/v1/lms/user/user-courses/?status=1&page=1&no_page=1&term=latest&uv_id=<uid>` | MuWinds `videoHelper.py:171-197`、heyblackC `videoHelper.py:152-163` |
| `chapter_old.json` | `GET /mooc-api/v1/lms/learn/course/chapter?cid=&term=latest&uv_id=&sign=` | MuWinds `videoHelper.py:171-199` |
| `progress_old.json` | `GET /video-log/get_video_watch_progress/?...` | MuWinds `videoHelper.py:46-85`；字段 `rate/watch_length/completed` |
| `heartbeat_old_request.json` | `POST /video-log/heartbeat/`，旧版单条 `heart_data` 示例 | MuWinds `videoHelper.py:78-126`、heyblackC `videoHelper.py:59-91`、RytterMohn `test2.py:193-212` |
| `course_list_new.json` | `GET /v2/api/web/courses/list?identity=2` | thuhollow2 `yuketang.py:478-488`、RytterMohn `test2.py:74-79`；无 Cookie 时线上返回 `401002 Cookie has no sessionid` |
| `classroom_new.json` | `GET /v2/api/web/classrooms/{classroom_id}?role=5` | hotwords123 `api.py:47-62` |
| `chapter_new.json` | `GET /mooc-api/v1/lms/learn/course/chapter`（pro 主机，带 `classroom-id` 头） | hotwords123 `api.py:64-87`、`main.py:131-168` |
| `leaf_info_new.json` | `GET /mooc-api/v1/lms/learn/leaf_info/{classroom_id}/{leaf_id}/` | hotwords123 `api.py:128-142`、`main.py:79-114` |
| `progress_new.json` | `GET /video-log/get_video_watch_progress/`（pro 主机） | hotwords123 `api.py:144-169`、`main.py:101-127` |
| `heartbeat_new_request.json` | `POST /video-log/heartbeat/`，新版 `heart_data`（含 ratechange + heartbeat） | hotwords123 `api.py:254-328`、`main.py:179-207` |
| `heartbeat_success.json` | 心跳成功壳（源码未校验完整 body，只排除 `success:false`） | thuhollow2 `yuketang.py:828-836`；**具体成功 JSON 未实测** |
| `heartbeat_error.json` | 心跳业务失败壳 | thuhollow2 同上 |
| `heartbeat_error_rate_limit.json` | 限速/排队响应中的文本特征 | MuWinds `videoHelper.py:129-146`、heyblackC `videoHelper.py:92-106` |
| `heartbeat_error_anomaly.json` | 检出异常响应中的文本特征 | heyblackC `SingleVideoHelper.py:109-115` |
| `auth_error_observed.json` | 未带 `sessionid` 访问课程列表的线上错误（2026-12-27 实测无凭据探测） | 本次只读探测；字段来自响应 |
| `ws_authorize.json` / `ws_view_record_request.json` / `ws_view_record_success.json` / `ws_view_record_error.json` | 独立课件阅读 WebSocket `wss://{domain}/ws/` | thuhollow2 `yuketang.py:749-789`、hotwords123 `api.py:222-252` |

## 关键字段注意

- `heartbeat_old_request.json` 与 `heartbeat_new_request.json` 的字段值只是**自洽示例**：旧源码有不少硬编码（`d`、`cc`、`sp`、`lob`、`n`），不能把这些硬编码值当协议常量。推荐从 `leaf_info_new.json`、`progress_new.json` 动态取值。
- 新版 `progress_new.json` 用 `completed==1` 判完成；旧版代码有 `rate<=0.95` 循环，但最终也以服务端 `completed` 为准。
- `heartbeat_success.json` 采用 `{"success": true}` 作为常见成功壳；实际服务可能返回其它成功 JSON。适配器必须同时接受任意 HTTP 2xx 且非 `success:false` 的响应，并**重新 GET 进度**确认是否入账。
- 所有 `.example.invalid` 媒体/CDN 地址均为占位，不解析。
