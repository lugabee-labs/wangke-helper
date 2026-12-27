# 智慧树协议脱敏 fixture

> 全部为**按公开源码中的字段名与解析逻辑构造的合成样例**，不是真实账号抓包，也不含真实姓名、学校、Cookie、token 或课程密钥。数值/时间/课程名均为占位。
> 抓取日期：2026-12-27。

| 文件 | 对应接口/用途 | 来源依据 |
|---|---|---|
| `share_courses_list.json` | `onlineservice-api.../student/course/share/queryShareCourseInfo` | eplayn `_课程总览.py`、`docs/05` |
| `ai_courses_list.json` | `onlineservice-api.../student/queryStudentAICourseList` | eplayn `docs/05`、yhgeo `fucker.py:1517` |
| `query_course.json` | `studyservice-api.../learning/queryCourse` | eplayn `_共享课_视频.py:149`、Bao-qing `Zhihuishu.py:476` |
| `video_list.json` | `.../learning/videolist`（同时含多层 `videoSmallLessons` 与单视频 lesson） | eplayn `_共享课_视频.py:153-175`、Bao-qing `Zhihuishu.py:268-285` |
| `study_info.json` | `.../learning/queryStuyInfo`（字段拼写就是 `Stuy`） | eplayn `_共享课_视频.py:178-186` |
| `prelearning_note.json` | `.../learning/prelearningNote`，取 `data.studiedLessonDto.id` 作为 learningToken | eplayn `_共享课_视频.py:189-194` |
| `popup_pointer_info.json` | `.../popupAnswer/loadVideoPointerInfo` 弹题时间点 | eplayn `docs/04`、`_共享课_视频.py:267-271` |
| `popup_exam_question.json` | `.../popupAnswer/lessonPopupExam` 弹题详情；源码用 `questionOptions[].result == "1"` 取选项 id | eplayn `_共享课_视频.py:222-239` |
| `popup_exam_save_success.json` | `.../popupAnswer/saveLessonPopupExamSaveAnswer` 成功样例 | eplayn 同上 |
| `heartbeat_v2_request_decoded.json` | `.../learning/saveDatabaseIntervalTimeV2` 明文体（仅供离线编码测试；发送前需 AES 加密并删 `_note`） | eplayn `_共享课_视频.py:69-84,197-214` |
| `heartbeat_v2_success.json` | 主心跳成功壳 | eplayn `_共享课_视频.py:208-213`（判定 `code==0`） |
| `heartbeat_v2_error_captcha.json` | 易盾滑块 `-12` | eplayn `docs/04:211-220` |
| `heartbeat_v2_error_multi_play.json` | 多开播放 `-10` | 同上 |
| `heartbeat_v2_error_session.json` | 登录过期 `403` | 同上 |
| `hike_save_record_request.json` | `hike-teaching.zhihuishu.com/stuStudy/saveStuStudyRecord` URL 参数，含按 `salt` 算好的 MD5 示例 | yhgeo `sign.py`、`fucker.py:1120-1136` |
| `hike_save_record_success.json` / `hike_save_record_error.json` | 校内学分课上报响应壳 | yhgeo `DEVELOPMENT.md:210-220`、`fucker.py:1133-1136` |

## 编码校验

`heartbeat_v2_request_decoded.json` 中的 `sdsew` 对以下数组按 `zzpttjd` 循环 XOR + 两位十六进制编码：

```text
[100001, 1000309492, 1001248005, 9001001, 8001001, "0", 30, 120, 120, "AbCd1234zhs"]
```

`zwsds` 为 `base64("700000001")`；`dateFormate` 为占位毫秒时间戳。`ewssw` 为截短的 watchPoint 示例，不是 120 秒真实播放器的完整序列。

## 使用注意

- 含 `_note` 的 JSON 只用于说明，不应原样 POST；`queryShareCourseInfo` / `studyservice-api` 各接口的封装字段不同（`date` vs `dateFormate`），见 `zhihuishu.md`。
- 失败消息文本是示意，客户端应优先按顶层 `code` 分支，不要匹配中文文案。
