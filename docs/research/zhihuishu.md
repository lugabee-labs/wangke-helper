# 智慧树（知到）网页端协议研究

> 调研日期：2026-12-27（Asia/Shanghai）  
> 范围：公开仓库源码、README、协议逆向文档，加两次不带任何凭据的只读 HTTP 探测。**没有使用真实账号、没有登录、没有发送真实心跳或答题请求**。  
> 证据标记：**【源码实测】**＝上游作者称抓包/实测，或源码直接给出可运行实现；**【待线上复核】**＝仅单来源、或不同仓库互相矛盾；**【合成】**＝本仓库 fixture，不是服务端真实抓包。

---

## 0. 先给结论：智慧树不是一个接口，而是至少四套课程系统

| 课程/页面 | 主域名/页面 | 核心接口 | 纯 HTTP 可行性 | 建议优先级 |
|---|---|---|---|---|
| 共享课（知到学分课） | `studyvideoh5.zhihuishu.com` | `studyservice-api.zhihuishu.com`、`onlineservice-api.zhihuishu.com` | **可行，且已有 2026 实测脚本**：AES-128-CBC 硬编码密钥 + EV 编码 | ★★★ 首选实现 |
| 校内学分课（hike / 翻转课视频） | `hike.zhihuishu.com`、`hike-teaching.zhihuishu.com` | `studyresources.zhihuishu.com`、`hikeservice.zhihuishu.com` | **可行**：纯 GET + MD5 签名 | ★★☆ 第二实现 |
| 新形态 AI 智慧课 / 知识图谱课 | `ai-smart-course-student-pro.zhihuishu.com`、`kg-ai-run.zhihuishu.com` | `kg-ai-run.../run/gateway/t/stu/...` | **源码称已跑通，但仍带不确定性**：AES + RSA 公钥运算 + 动态密钥 + `XQJZXHIZ` 头 | ★☆☆ 先做只读课程/节点，心跳按实验特性 |
| AI 智课 / polymas 翻转课 | `hike-teaching-center.polymas.com`、`cloudapi.polymas.com` | `/student-course/...` JSON | **可行**：JSON + `Authorization: <jt-cas>` | ★☆☆ 视课程来源按需 |

关键结论：

1. **共享课不需要浏览器 JS、WASM 或动态签名**。加密算法与密钥就写在前端里，且已被多个仓库移植到 Python/Go。Rust 可用 `aes` + `cbc` + `base64` + `serde_json` 完整实现课程发现、任务发现、进度心跳；弹题如果接口仍返回正确选项标记，也能纯 HTTP 作答。
2. **手动粘贴 Cookie 可行，但必须粘对**：核心是 `CASLOGC`（URL 编码 JSON，里面有 `uuid`、`userId`）和 `jt-cas`（JWT，源码称约 24h 过期），不是单独一个 `uuid` 或 `JSESSIONID`。最稳妥是导入浏览器对 `studyservice-api.zhihuishu.com` 实际发出的完整 `Cookie` 请求头，然后按需补 `exitRecod_<uuid>=2`。
3. **账号密码登录不建议实现**：2026 实测源码明确说必须带网易易盾滑块 token，否则 `status -1/-4`；扫码登录更稳定且同样可纯 HTTP 生成二维码、轮询、换取 Cookie。滑块验证码是纯 HTTP 客户端唯一无法自动完成的环节，遇到 `-12` 必须停下来人工处理。
4. **心跳进度是客户端上报，服务端校验并持久化**。客户端从服务端读已有 `studyTotalTime` / `watchState`，接着计算并上报 `ewssw/sdsew/zwsds`；服务端在源课程完成阈值（源码称 **81%**）时把 `watchState` 置 1。不要实现成“服务端会自己走时间”。
5. 共享课的 `saveDatabaseIntervalTimeV2` 官方前端约 **300 秒**上报一次；不要在循环里每秒连发。连续短间隔写请求会触发 `-12` 易盾验证码（源码有踩坑记录）。

### 选材：从 q08/q09 搜索 JSON 里保留的 2024–2026 活跃仓库

| 仓库 | Star | 最近 push | 用途/结论 |
|---|---:|---|---|
| `CXRunfree/Autovisor` | 1077 | 2026-09-24 | 浏览器自动化/融合共享课 DOM，不代表纯 HTTP 协议；只作 UI 现状参考 |
| `Bao-qing/zhihuishu` | 83 | 2024-04-12 | Python + AES，早期账号密码/易盾流程与旧版 `saveDatabaseIntervalTimeV2` 参数可互证 |
| `666cy666/Script-Zhihuishu` | 70 | 2024-11-09 | Selenium 浏览器路线，验证“前端仍可驱动”，不是协议主证据 |
| `eplayn/zhihuishu-toolkit` | 2 | 2026-10-11 | **2026-09/10 实测协议文档与可运行 Python**：共享课、新形态课、课程总览；本报告首选来源 |
| `yhgeo/fuckZHS` | 4 | 2026-10-06 | 2026 维护 fork：共享课、hike、polymas AI 多系统实现，含签名盐与修复记录 |
| `mhpmc/ZhiHuiShuMeow2.0` | 4 | 2026-10-24 | 2026 知识图谱/翻转课 AI 课程实现，`kg-ai-run` + 翻转树接口 |
| `yatori-dev/yatori-go-core` | — | 2026 活跃 | `api/zhihuishu`：扫码登录原型、AES/EV/MD5 签名 helper；没有 yuketang 实现 |

> 这些仓库来自 `research/raw/q08_zhihuishu_shua.json`（39 条）和 `q09_yuketang_auto.json`（100 条）筛选；完整快照、tree SHA 与下载 URL 见 [`upstream/zhihuishu/_sources.md`](upstream/zhihuishu/_sources.md)。

---

## 1. 登录与 Cookie

### 1.1 Cookie 到底需要哪些

以 2026-09 共享课实测仓库为准（[eplayn docs/04:47-57](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L47-L57)）：

- `studyservice-api.zhihuishu.com` 能看到的 Cookie 全景大致为：
  `locale, CASTGC, CASLOGC, jt-cas, Hm_lvt_…, HMACCOUNT, exitRecod_<uuid>, Hm_lpvt_…, acw_tc, SERVERID`。
- 分层看：
  - CAS 票据：`CASTGC`、`CASLOGC`、`jt-cas`（及可能出现的 `JSESSIONID`/`SESSION`，若浏览器实际发了就一起带）；
  - 业务身份：`CASLOGC`（解析后得到 `uuid`、`userId`）；
  - 风控/路由：`SERVERID`、`acw_tc`、`INGRESSCOOKIE`、`exitRecod_<uuid>`。
- **不能只粘 `uuid`**：`uuid` 不是独立的业务 Cookie 键，而是 `CASLOGC` URL 解码后的 JSON 字段；`getMainCode()` = `uuid + "zhs"`，上报时进入 `sdsew` 第 10 项（[eplayn docs/04:34-45](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L34-L45)）。

`CASLOGC` 结构（URL 编码的 JSON，脱敏示意）：

```json
{"realName":"<NAME>","myuniRole":0,"myinstRole":0,"userId":1000001,
 "headPic":"<URL>","uuid":"AbCd1234","mycuRole":0,"username":"<HASH>"}
```

**导入建议**：让用户登录后，从浏览器 DevTools → Network 中任一 `studyservice-api.zhihuishu.com` 或 `onlineservice-api.zhihuishu.com` 请求复制完整 `Cookie` 请求头值。项目保存为单个 `cookie_header` 字符串；发请求时显式设置 `Cookie` 头，避免 Rust cookie store 的域匹配把 `jt-cas`/`CASLOGC` 漏掉。若 `exitRecod_<uuid>` 不存在，可按源码补 `; exitRecod_<uuid>=2`（[eplayn `_共享课_登录.py`:205-213](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_登录.py#L205-L213)，[yhgeo `fucker.py`:143-158](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L143-L158)）。

### 1.2 扫码登录链路（纯 HTTP）

以 eplayn `_共享课_登录.py` 的 2026 实测实现为准（[L40-L44](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_登录.py#L40-L44)、[L151-L229](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_登录.py#L151-L229)）：

1. `GET https://passport.zhihuishu.com/qrCodeLogin/getLoginQrImg`  
   → JSON：`qrToken`（字符串）、`img`（base64 PNG）。用 `qrToken` 轮询。
2. `GET https://passport.zhihuishu.com/qrCodeLogin/getLoginQrInfo?qrToken=<qrToken>`（约每 0.5s）  
   `status`：`-1` 未扫、`0` 已扫码待手机确认、`1` 已确认（响应含 `oncePassword`）、`2` 二维码过期、`3` 用户取消。
3. `status == 1` 后：  
   `GET https://passport.zhihuishu.com/login?pwd=<oncePassword>&service=https://cloudapi.polymas.com/oauth/login/ssoLogin?redirect=https://www.zhihuishu.com`，跟随重定向（`allow_redirects=true`）。
4. 检查 Cookie jar 是否包含 `CASLOGC`；URL 解码后取 `uuid`；补 `exitRecod_<uuid>=2`。
5. 保存完整 Cookie 头与 UA；后续携带该 Cookie 调 `studyservice-api` / `onlineservice-api`。

旧版/另一条 SSO service（yhgeo 的 2026 测试兼容路径）：

```text
https://passport.zhihuishu.com/login?service=https://onlineservice-api.zhihuishu.com/login/gologin
```

扫码确认后从 `getLoginQrInfo` 取 `oncePassword`，再 `GET passport.zhihuishu.com/login?pwd=<oncePassword>`；代码见 [yhgeo `fucker.py`:220-266](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L220-L266)。如果新链路拿不到 `CASLOGC`，可尝试这个 service。

`jt-cas` 是 JWT，eplayn 注释称有效期约 24 小时，过期后 `CASTGC` 也一并失效、必须重新扫码（[`_共享课_登录.py`:4-11](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_登录.py#L4-L11)）。可用 JWT payload 的 `exp` 做提前预警，但是否真有效必须以业务接口为准。

### 1.3 账号密码登录与验证码

- eplayn 2026 实测：`POST user.zhihuishu.com/zhsuser/login/account` 加密账密/扫码，但密码登录现在必须带易盾滑块 token，否则 `status=-1`（未带 validate）/`-4`（滑块校验失败）；因此该仓库只用二维码（[`_共享课_登录.py`:4-11](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_登录.py#L4-L11)）。
- `yhgeo/fuckZHS` 的 README 更直接：`qrlogin` 被强制启用，账号密码参数当前无效（[README:296-303](upstream/zhihuishu/yhgeo__fuckZHS/README.md#L296-L303)）。
- 旧仓库 `Bao-qing/zhihuishu` 保留了账密登录、易盾滑块/轨迹模拟（`captcha/captcha.py`、`captcha/yidun_encrypt.py`），但这是 2024 年路线，风控强、维护成本高，**不纳入 Rust 第一版**。

**结论**：验证码/滑块不应尝试在纯 HTTP 客户端里自动绕过；Cookie 导入或二维码扫码 + 遇 `-12` 暂停提示是正确产品形态。

### 1.4 会话有效性检查

- `onlineservice-api.zhihuishu.com/gateway/f/v1/login/getLoginUserInfo` 不带 Cookie 返回 `{"result":null,"code":403,"message":"未登录","errMsg":null}`（2026-12-27 无凭据只读探测）。
- 但 `studyservice-api.../gateway/f/v1/login/getLoginUserInfo` 不带 Cookie 却返回 `{"code":200,"message":null,"data":{"uuid":""}}`（同次探测）——所以 **不要拿 studyservice 的 `getLoginUserInfo` 的 code==200 判断登录有效**，要检查 `data.uuid` 非空。
- 推荐验证：`POST queryShareCourseInfo`（HOME_KEY）返回 `code==200` 且 `result` 存在；或 `POST onlineservice...queryStudentAICourseList`。失效时可能是 `code==403` / 网关错误页 / 空 `result`。

### 1.5 单点登录副作用

eplayn 文档提醒：别处重新登录后，当前 `jt-cas`/`CASLOGC` 会话立即失效（[docs/04:54-57](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L54-L57)）。Rust 客户端因此应允许“Cookie 失效 → 标记会话无效，提示重新导入/扫码”，不要在失败后无限重试。

---

## 2. 课程列表

### 2.1 共享课列表（知到学分课）

**请求**

```http
POST https://onlineservice-api.zhihuishu.com/gateway/t/v1/student/course/share/queryShareCourseInfo
Content-Type: application/x-www-form-urlencoded
Origin: https://onlineweb.zhihuishu.com
Referer: https://onlineweb.zhihuishu.com/
Cookie: <完整浏览器 Cookie>

secretStr=<AES-128-CBC/PKCS7/Base64(JSON)> & date=<epoch_ms>
```

- 密钥：`HOME_KEY = 7q9oko0vqb3la20r`；IV：`1g3qqdh4jvbskb9x`。
- 加密前明文（紧凑 JSON 即可）：`{"status":0,"pageNo":1,"pageSize":50,"date":1791625800000}`。
- **注意**：`onlineservice-api` 用 `date` 而不是 `dateFormate`。eplayn 实测代码（[`_课程总览.py`:43-48,66-76](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_课程总览.py#L43-L48)）与 Bao-qing（[`Zhihuishu.py`:64-87](upstream/zhihuishu/Bao-qing__zhihuishu/Zhihuishu.py#L64-L87)）都用 `date`；`yhgeo` 通用封装误写成 `dateFormate`（[fucker.py:387-392](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L387-L392)、[697-712](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L697-L712)），实现时优先用 `date`。若返回 400/AES 参数异常，再以实际抓包核对。
- `Content-Type` 必须是 `application/x-www-form-urlencoded`；用 JSON body 会得到 `code=400` 的 AES 解密异常（eplayn [docs/05:14-27](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/05-课程总览协议.md#L14-L27)）。

**响应与字段映射**

```json
{"result":{"totalCount":2,"courseOpenDtos":[
  {"courseId":21000001,"courseName":"<课程名>","teacherName":"<教师>","lessonName":"<最近小节>",
   "progress":"81.5%","recruitId":100001,"secret":"<recruitAndCourseId>","schoolName":"<学校>",
   "courseStartTime":1782835200000,"courseEndTime":1798732799000,"courseType":1}
]},"code":200}
```

| 目标字段 | 源字段 | 说明 |
|---|---|---|
| 课程 ID（查询用） | `courseOpenDtos[].recruitAndCourseId` | 同对象 `secret` 字段；后续 `queryCourse/videolist` 的 `recruitAndCourseId` |
| 课程 ID（展示/上报） | `courseId` | 数字；上报 `courseId` 用它 |
| 课程名 | `courseName` | — |
| 班级/学期标识 | `recruitId` | 后续 `queryStuyInfo/prelearningNote/弹题` 必带 |
| 学期/班级展示 | `schoolName`、`teacherName`、`lessonName`、进度 `progress` | 可展示，不参与心跳 |
| 课程类型 | `courseType` | 本列表为共享课；区别于新形态课 |

分页：`pageNo` 从 1 开始，直到 `pageNo * pageSize >= totalCount`；`pageSize` 可用 5（yhgeo）或 50（eplayn），建议 20–50 但确认 `totalCount`。eplayn 代码见 [L81-90](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_课程总览.py#L81-L90)；fh 分页实现见 [fucker.py:381-400](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L381-L400)。

### 2.2 新形态 AI 智慧课列表

```http
POST https://onlineservice-api.zhihuishu.com/gateway/t/v1/student/queryStudentAICourseList
Content-Type: application/x-www-form-urlencoded
Cookie: ...
secretStr=<HOME_KEY 加密的 {"status":3,"date":...}> & date=<ms>
```

响应 `rt[]`（eplayn [docs/05:51-69](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/05-课程总览协议.md#L51-L69)）：

| 源字段 | 含义/映射 |
|---|---|
| `courseId`（字符串） | 新形态课 ID（`scMapUid`），后续 `kg-ai-run` 用 |
| `classId` | 班级 ID，后续必带 |
| `courseName`、`className`、`teacherUserName`、`schoolId` | 展示信息 |
| `schedule` | 学习进度百分数 |
| `mastery` | 掌握度百分数 |
| `status`、`linkUrl` | 状态与跳转地址（`ai-smart-course-student-pro.zhihuishu.com/...`） |

候选与源码：[eplayn `_课程总览.py:87-90,123-141`](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_课程总览.py#L87-L90)；[yhgeo `fucker.py:1517-1527`](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L1517-L1527)（`ok_code=None`，直接取 `rt`）。

### 2.3 校内学分课（hike）列表

```http
GET https://hikeservice.zhihuishu.com/student/course/aided/getMyCourseList
  ?uuid=<uuid>&data=<UTC时间 YYYY-MM-DDTHH:MM:SS.mmmZ>
Cookie: ...
```

响应取 `result.startInngcourseList`（[yhgeo `fucker.py`:947-963](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L947-L963)）。这是独立于知到共享课的另一套页面；`courseId` 是 URL 里的校内课 ID。

### 2.4 polymas AI 智课列表（备用）

`GET https://cloudapi.polymas.com/user/user/v2/get-current-user-detail`（POST `{}`）取 `data.schoolInfo.nid` / `schoolCertificationNid`；再 `POST https://cloudapi.polymas.com/student-course/student/index/queryStudentCourse` JSON `{keyword:"",term:"",schoolId:nid,status:2,page:1,size:16}` → `data.list[].courseId/terms/studentClasses`。请求头 `Authorization: <jt-cas 原始值>`（**不带 Bearer**，见 [yhgeo `fucker.py`:1144-1209](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L1144-L1209)）。课程少时才需要。

---

## 3. 章节/视频任务发现

### 3.1 共享课：3 次请求即可得到完整任务与状态

选定一门共享课（`RAC = secret/recruitAndCourseId`）后：

| 步 | 方法与 URL | 加密密钥 | 明文参数 | 用途/响应字段 |
|---|---|---|---|---|
| 0（可选） | `GET https://studyservice-api.zhihuishu.com/login/gologin?fromurl=<URL编码的 studyh5 视频页>` | 无 | `fromurl=https://studyh5.zhihuishu.com/videoStudy.html#/studyVideo?recruitAndCourseId=<RAC>` | 跨站换票/预热；eplayn 直接带 Cookie 调业务接口也可用 |
| 1 | `POST /gateway/t/v1/learning/queryCourse` | `VIDEO_KEY` | `{"recruitAndCourseId":"<RAC>","dateFormate":<ms>}` | `data.recruitId`、`data.courseInfo.courseId`、`data.courseInfo.name`、`data.courseInfo.canJumpChapter`、`data.classId`、`data.hasHabbitScore`、`data.studyStatus` |
| 2 | `POST /gateway/t/v1/learning/videolist` | `VIDEO_KEY` | `{"recruitAndCourseId":"<RAC>","dateFormate":<ms>}` | `data.courseId`、`data.videoChapterDtos[]` 章节/lesson/video 树 |
| 3 | `POST /gateway/t/v1/learning/queryStuyInfo`（拼写就是 `Stuy`） | `VIDEO_KEY` | `{"lessonIds":[...],"lessonVideoIds":[...],"recruitId":<recruitId>,"dateFormate":<ms>}` | `data.lv[str(smallLessonId)]` 或 `data.lesson[str(lessonId)]` → `{watchState, studyTotalTime, ...}` |

以上 URL 均基于 `https://studyservice-api.zhihuishu.com`，body 为 `secretStr=<AES>&dateFormate=<ms>`，`Content-Type: application/x-www-form-urlencoded`，`Origin/Referer: https://studyvideoh5.zhihuishu.com/`。参考 [eplayn `_共享课_视频.py`:107-181](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_视频.py#L107-L181)；[yhgeo `fucker.py`:731-763](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L731-L763)。

**`videoChapterDtos` 递归结构**（按源码解析逻辑，fixture 见 [`fixtures/zhihuishu/video_list.json`](fixtures/zhihuishu/video_list.json)）：

```text
data.videoChapterDtos[]
  ├─ id                → chapterId
  ├─ name              → 章节名
  └─ videoLessons[]
       ├─ id          → lessonId（大节）
       ├─ name
       ├─ chapterId
       ├─ ishaveChildrenLesson
       ├─ videoSmallLessons[]（当 ishaveChildrenLesson=true）
       │    ├─ id       → smallLessonId（queryStuyInfo 的 lv 键；上报/弹题的 lessonVideoId）
       │    ├─ videoId  → 视频 ID（player/弹题/上报 index3）
       │    ├─ name
       │    └─ videoSec → 视频时长（秒）
       └─ videoId / videoSec（当该 lesson 直接就是一个视频时；smallLessonId 记 0）
```

**重要规范化**：

- `lessonIds` 收集每个 `videoLessons[].id`；
- `lessonVideoIds` 只收集 `videoSmallLessons[].id`（非 0）；
- 直接视频（无 `videoSmallLessons`）：`lessonId = l.id`、`smallLessonId = 0`、`videoId = l.videoId`、`videoSec = l.videoSec`；`queryStuyInfo` 状态回退到 `data.lesson[str(lessonId)]`，上报时 `sdsew` 第 2/3 项分别填 `lessonId/0`；
- 多层视频：`lessonId = l.id`，`smallLessonId = 子项.id`，`chapterId = ch.id`（不是子项可能没有的 `chapterId`）。

代码依据：[eplayn `_共享课_视频.py`:156-175`](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_视频.py#L156-L175)、[Bao-qing `Zhihuishu.py`:268-285`](upstream/zhihuishu/Bao-qing__zhihuishu/Zhihuishu.py#L268-L285)。

### 3.2 共享课的单视频附属发现（按需）

每个视频真正开始前/进行中需要：

| 用途 | 方法与路径（`studyservice-api.../gateway/t/v1`） | 明文参数 | 响应取值 |
|---|---|---|---|
| 拿 `learningTokenId` | `POST /learning/prelearningNote` | `ccCourseId=courseId, chapterId, isApply:1, lessonId, lessonVideoId=smallLessonId, recruitId, videoId` | `data.studiedLessonDto.id`（数值，如 `700000001`） |
| 弹题时间点 | `POST /popupAnswer/loadVideoPointerInfo` | `lessonId, lessonVideoId, recruitId, courseId` | `data.questionPoint[]`：`{timeSec, questionIds}` |
| 取弹题 | `POST /popupAnswer/lessonPopupExam` | `lessonId, lessonVideoId, questionIds` | `data.lessonTestQuestionUseInterfaceDtos[0].testQuestion` |
| 交弹题 | `POST /popupAnswer/saveLessonPopupExamSaveAnswer` | `courseId, recruitId, testQuestionId, isCurrent:"1", lessonId, lessonVideoId, answer:"1,2", testType:0` | `code==0` |

说明：`questionIds` 在 yhgeo 中直接取 `questionIds`（可能是列表/字符串），eplayn 用 `str(q["questionIds"])`；实现时应先按实际 JSON 类型序列化，若为数组则用逗号拼接（参考 eplayn L217-243）。

### 3.3 新形态 AI 智慧课的任务树（只读路径）

1. `POST https://kg-ai-run.zhihuishu.com/run/gateway/t/stu/knowledge-study/course-basic`（`courseId`,`classId`）  
   → `data.courseName`、`data.knowledgeStatistics`、`data.cakeThemeList[].knowledgeList[]`（`knowledgeId`,`knowledgeName`,`studyProgress`）。
2. 对每个知识节点：`POST .../stu/resources/list-knowledge-resource`（`courseId`,`classId`,`knowledgeId`）  
   → `data.resourceList[].resourcesDetail`：`resourcesUid`、`resourcesName`、`resourcesDataType`（`11` PPT、`21` 同步视频、`22` OSS 视频）、`resourcesFileId` / `resourcesFileSubId`、`refPartTime`。
3. 时长/完成度：`POST .../stu/studyRecord/get-knowledge-video-time`（`courseId,classId,knowledgeId`）→ `data[resourcesUid]` 秒；`POST .../stu/resources-lab/get-video-time`（`courseId,classId,videoIdList:[fileId]`）→ `data[0].time`。

请求封装为 **JSON**：`Content-Type: application/json;charset=UTF-8`，body `{"secretStr": AES(AI_KEY, 明文含 dateFormate), "date": <ms>}`，带 `XQJZXHIZ` 头、`Origin/Referer: https://ai-smart-course-student-pro.zhihuishu.com`（[eplayn `_新课程_学习进度.py`:60-90](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_新课程_学习进度.py#L60-L90)）。这与共享课的 `application/x-www-form-urlencoded` 封装不同，**不能混用**。

### 3.4 hike 校内课任务树

1. `GET https://studyresources.zhihuishu.com/studyResources/stuResouce/queryResourceMenuTree?courseId=<id>&_=<ms>` → `rt` 为节点数组；每个节点含 `id`、`name`、`childList`、`dataType`、`studyTime`、`totalTime`。`childList` 存在的是章节；没有 `childList` 的是文件。
2. 叶子 `dataType == 3` 是视频；用 `GET .../stuResouce/stuViewFile?courseId=<id>&fileId=<leafId>&_=<ms>` 取 `rt.dataId`、`rt.totalTime`、`rt.studyTime`、`rt.dataType`。
3. 参考 [yhgeo `fucker.py`:1044-1085,1104-1118](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L1044-L1118)。全部为 JSON/HTML 页面不参与解析，不需要读 HTML。

### 3.5 需要几次请求 / HTML 还是 JSON

- **共享课**：列出课程 1 次（可能分页）；选定课程后 `queryCourse` + `videolist` + `queryStuyInfo` 共 **3 次** 就能知道所有章节、视频 ID、`videoSec`、已有 `studyTotalTime`、`watchState`；开始每个视频再 `prelearningNote` 1 次，有弹题则 `loadVideoPointerInfo` 1 次。
- **新形态课**：`course-basic` 1 次 + 每个知识节点 `list-knowledge-resource` 1 次 + 对视频文件按需 `get-video-time`/`get-knowledge-video-time`；节点数 N 时约 2N+1 次，不能像共享课一样固定 3 次。
- **hike**：`queryResourceMenuTree` 1 次（整棵树）；每个视频按需 `stuViewFile` 1 次。均为 JSON（`queryResourceMenuTree` 的 `rt` 直接是数组；`stuViewFile` 的 `rt` 是对象）。

---

## 4. 视频进度心跳

### 4.1 共享课主心跳：`saveDatabaseIntervalTimeV2`

#### 4.1.1 请求原文

```http
POST https://studyservice-api.zhihuishu.com/gateway/t/v1/learning/saveDatabaseIntervalTimeV2
Content-Type: application/x-www-form-urlencoded
Origin: https://studyvideoh5.zhihuishu.com
Referer: https://studyvideoh5.zhihuishu.com/
Cookie: <完整 Cookie>
User-Agent: <Chrome UA>

secretStr=<AES-128-CBC/PKCS7/Base64(明文 JSON)> & dateFormate=<epoch_ms>
```

- 密钥 `VIDEO_KEY = b"azp53h0kft7qi78q"`，IV `b"1g3qqdh4jvbskb9x"`；`dateFormate = floor(time.time()) * 1000`（恒以 `000` 结尾；加密体里面一份，外层表单又一份）。
- 加密前 JSON 示例（对应 fixture [`heartbeat_v2_request_decoded.json`](fixtures/zhihuishu/heartbeat_v2_request_decoded.json)）：

```json
{
  "ewssw": "0,1,26,28,30",
  "sdsew": "<EV_HEX>",
  "zwsds": "<BASE64(TOKEN_ID)>",
  "courseId": 21000001,
  "dateFormate": 1791625800000
}
```

#### 4.1.2 全部参数与来源

| 字段 | 类型 | 构造/来源 |
|---|---|---|
| `courseId` | int | `queryCourse.data.courseInfo.courseId` |
| `ewssw` | string | `watchPoint`：初始 `"0,1"`；每约 1.99s 追加 `floor(totalStudyTime/5)+2`；每次上报后重置为 `"0,1"` |
| `sdsew` | string | 10 元素数组经 EV 编码的十六进制串，见下表 |
| `zwsds` | string | `base64(str(studiedLessonDto.id))`；token 来自 `prelearningNote` |
| `dateFormate` | int(ms) | 服务端/本地时间戳，位于加密体内；同时外层表单再带一次 |

`sdsew` 解码后数组（eplayn 文档称从线上播放器反混淆得到，[docs/04:153-168](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L153-L168)）：

| 下标 | 值 | 来源 |
|---:|---|---|
| 0 | `recruitId` | `queryCourse.data.recruitId` |
| 1 | `lessonId` | 大节 ID（`videoLessons[].id`） |
| 2 | `smallLessonId` | 子视频 ID；直接视频为 `0` |
| 3 | `videoId` | `videoSmallLessons[].videoId`（或直接 lesson 的 `videoId`） |
| 4 | `chapterId` | 章节 `videoChapterDtos[].id` |
| 5 | `studyStatus` | 会话/章节状态，通常 `"0"` 或 `0`（eplayn 取 `data.studyStatus`） |
| 6 | `playTimes` | **本次上报周期内**新增的播放秒数（delta，不是累计） |
| 7 | `totalStudyTime` | 累计已上报/已学秒数（从 `queryStuyInfo` 的 `studyTotalTime` 续起） |
| 8 | 播放位置（秒） | 最新实测前端为 `round(player.getPosition())`，通常≈`totalStudyTime`；旧 fork 用 `HH:MM:SS` 字符串 |
| 9 | `uuid + "zhs"` | `CASLOGC.uuid` + `"zhs"`（不是 numeric `userId`） |

> 关于第 8 项：eplayn 2026 文档/代码（[docs/04:165](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L165)、[`_共享课_视频.py`:202-204](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_视频.py#L202-L204)）明确是**数值秒**；`yhgeo/fucker.py:889-900` 与 `Bao-qing/Zhihuishu.py:612` 用 `HMS(seconds=...)` 的 `HH:MM:SS` 字符串。两代客户端都曾工作，说明服务端可能兼容两种格式；Rust 先按 2026 实测数值发送，若返回 `422` 再用 HMS 字符串回退，并记录日志。

#### 4.1.3 EV 编码（`sdsew`）

```python
KEY = "zzpttjd"
def ev_encode(arr):
    s = ";".join(str(x) for x in arr)
    out = []
    for i, ch in enumerate(s):
        n = ord(ch) ^ ord(KEY[i % len(KEY)])
        h = format(n, "x")
        if len(h) < 2:
            h = "0" + h
        out.append(h[-4:])   # 普通 ASCII 结果通常是 2 位十六进制
    return "".join(out)
```

参考 [eplayn `_共享课_视频.py`:75-84](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_视频.py#L75-L84)、[yhgeo `zd_utils.py`:59-77](upstream/zhihuishu/yhgeo__fuckZHS/zd_utils.py#L59-L77)。

#### 4.1.4 时间线、频率、完成判据

eplayn 文档（[docs/04:124-183](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L124-L183)）列出的真实前端定时器：

| 定时器 | 周期 | 动作 |
|---|---:|---|
| `learningTimeRecord` | 1990ms | 计算并追加 `watchPoint` 值 |
| `totalStudyTimeFun` | 4990ms | `totalStudyTime += 5 * playRate`，`totalTimeFinish += 5 * playRate`，`playTimes += 5 * playRate` |
| `svcpEveryOnceInAWhile`（缓存上报） | 180000ms | `saveCacheIntervalTime`（旧接口，V2 已不必须） |
| `saveDdsjkTimeInWhileFn`（主上报） | 300000ms | 若 `playTimes > 5`（或 `force=true` 切视频）才真正调用 `saveDatabaseIntervalTimeV2` |

- **完成判据**：前端 `computeProgree()` 得 `percentage >= 81` 时 `isStudiedLesson = 1`；服务端持久化后 `queryStuyInfo` 返回 `watchState == 1`。eplayn 实现以 `DONE_PCT = 0.81` 作为本地目标，并在结束时重拉 `queryStuyInfo` 检查。不要用 HTTP 200 判断完成。
- **续播**：先用 `queryStuyInfo` 取每视频 `studyTotalTime` 作为 `study` 初值，`need = ceil(videoSec * 0.81)` 或更保守 `videoSec`；真实完成以 `watchState==1` 为准。
- **不要过快**：eplayn 源码注释明确“两次上报间隔必须 >= 300s（官方）；曾因 12 秒连发触发易盾 -12”，并把 `MIN_GAP` 设 60s 仅用于最终补报；yhgeo fork 把上报间隔设为 `90±15s` 以避免每 30s 的旧实现触发滑块（[fucker.py:135-137,604-609](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L135-L137)）。**建议 Rust 按官方 300s 或 90–300s 之间的保守值，且上报前不得让 `totalStudyTime > videoSec`**；遇到 `-12` 立即停止并发提示，绝不紧接重试。
- **服务端错误码**（eplayn [docs/04:211-220](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L211-L220)）：

| code | 含义 | 适配动作 |
|---:|---|---|
| `0` | 成功 | 更新本地 `lastReportedStudy`，重置 `wp`、`playTimes`，继续到完成 |
| `-9` | 学习时间已结束/不再计进度 | 停止该课，提示 |
| `-10` | 多开播放/并发播放 | 停止所有并发视频，提示关掉其他端 |
| `-12` | 需要易盾滑块验证 | 立即停心跳，提示用户在浏览器打开视频处理，冷却后再继续；**不要重试** |
| `403` | 登录过期 | 会话失效，回登录/扫描 |
| `422` | 参数/状态异常 | 校验字段类型/顺序，停止并记录请求 ID |
| 其它 | 未知 | 记录 `code/message`，最多一次退避后人工处理 |

#### 4.1.5 弹题处理（共享课）

确定是否弹题与何时弹题：

1. `loadVideoPointerInfo` 返回 `data.questionPoint`（按 `timeSec` 升序）；每个点包含 `timeSec`、`questionIds`。
2. 播放进度跨过 `timeSec` 时，调用 `lessonPopupExam`（`lessonId`, `lessonVideoId`, `questionIds`），从 `data.lessonTestQuestionUseInterfaceDtos[0].testQuestion` 取题面与 `questionOptions`。
3. 正确选项在 `questionOptions[].result == "1"`（来自 eplayn 2026 代码），把对应 `id` 用 `,` 连接作为 `answer`；若多个正确则都选。
4. 调 `saveLessonPopupExamSaveAnswer`，字段见 3.2。保存成功 `code==0` 后把该 `questionIds` 记入 `done` 集合，继续播放。
5. 若接口不再返回 `result`（上游 README 也提醒“答案已无法从雨课堂前端获取”，那是雨课堂；智慧树目前 eplayn 实测仍返回 `result`），则无法纯协议作答，需要 UI 人工或 LLM/OCR；产品上应停在弹题点并提示。

弹题通常发生在播放中途；eplayn 在每轮 1.99s 循环里检查 `cur >= q["timeSec"]`（[`_共享课_视频.py`:217-243,299-300](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_视频.py#L217-L243)）。注意有些弹题最后时间点可能晚于 81% 阈值，所以目标 `need` 至少要覆盖最后一个弹题时间点（yhgeo 的 `end_time = max(videoSec * end_thre, questions[0].timeSec)` 逻辑可借鉴）。

#### 4.1.6 缓存上报接口（旧，不建议）

`POST .../learning/saveCacheIntervalTime` 的明文参数是 `{"watchPoint": "...", "ev": "<EV>", "learningTokenId": "<base64>"}`（注意字段名不是 V2 的 `ewssw/sdsew/zwsds`）；`ev` 数组与 V2 不同（9 项，V2 替换了 `studyStatus` 等）。见 yhgeo [fucker.py:914-942](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L914-L942)。2026 eplayn 已不发送缓存心跳（源码写死 `if False`），Rust 第一版只实现 V2 即可。

### 4.2 新形态 AI 智慧课心跳

以 eplayn 2026-10 实测源码为准（[`_新课程_学习进度.py`:128-221](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_新课程_学习进度.py#L128-L221)；协议文档 [01:109-147](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/01-新形态课程-学习进度协议.md#L109-L147)）：

- **课程核心服务**：`https://kg-ai-run.zhihuishu.com/run/gateway/t`
- **封装**：`Content-Type: application/json;charset=UTF-8`；body `{"secretStr": AES(AI_KEY, payload), "date": <epoch_ms>}`；`AI_KEY=hw2fdlwcj4cs1mx7`、IV 同 `1g3qqdh4jvbskb9x`；payload 内自动补 `dateFormate`；请求头带 `XQJZXHIZ`（eplayn 代码常量 `8Pf5k3SZClxzWLnff1mMEw==`）以及共享课的 Cookie。
- **成功码**：`code == 200`（不是 0）。
- **三个上报接口**：

| 接口 | 请求字段 | 语义 |
|---|---|---|
| `POST /stu/studyRecord/study` | `courseId, knowledgeId` + 可选 `resourceId (resourcesUid)`、`fileId`、`lastWatchTime`；文档另见 `source:1, studyFileType:2, dateFormate` | 文档称每 ~2s 一次的小心跳/学习记录；代码在 `beat` 里按资源类型带 `resourceId` 或 `fileId/lastWatchTime` |
| `POST /stu/studyRecord/report` | `courseId, classId, fileId, studyTotalTime(增量, 默认10), lastWatchTime, knowledgeId, shareCourseId:"", watchUId:1, nodeType:0` | 文档称每 ~60s 上报播放进度；eplayn 实现每个资源从当前已学秒数开始，以 `pos += 10`、`lastWatchTime=pos`、`studyTotalTime=10` 循环到 `refPartTime+20` |
| `POST /stu/studyRecord/completed` | `courseId, knowledgeId, classId, resourcesUid, watchUId:1` | 标记资源完成；`resourcesDataType 11/21` 可直接标；`22` 需先让 `get-knowledge-video-time >= refPartTime`，再 report 到门槛以上再标 |

- 资源加载辅助：`get-ppt-page`、`get-ppt-detail-v2`、`get-video-time`、`list-knowledge-resource` 等（见 3.3）。对 `resourcesDataType == 21` 用 `resourcesFileSubId` 作为 `fileId`；`22` 用 `resourcesFileId`。
- **不确定性**：① `XQJZXHIZ` 固定值只在 eplayn 的课程样本中验证，文档称由 `yxyz(mapUid, AIK[6])` 生成且会话内恒定；是否跨账号/跨课程通用未知；② 文档 01 提到密钥通过 `appcomm-user.zhihuishu.com/c/has?secretStr=RSA(...)` 动态取，`cKey` 可从响应 `rt.sl` 用固定公钥做 RSA 公钥运算（`pow(bytes_to_long(sl), 65537, n)`）解出，但正确请求参数（`uid` vs `secretStr`）尚列为待解决；③ 不同动作是否强制要求 `study` 再 `report` 才能 `completed`，代码里同时有 `beat`/`report`/`mark`，建议按源码顺序执行但用 `code/message` 验证。

如果 Rust 要完整支持新形态课，需实现 RSA 公钥运算（1024-bit, e=65537）+ AES + JSON；`XQJZXHIZ` 若固定失效则无法纯 HTTP。**建议将新形态课作为实验模块，失败时回退浏览器或提示暂不支持。**

### 4.3 hike 校内学分课进度心跳（MD5 签名）

- **上报 URL**：`GET https://hike-teaching.zhihuishu.com/stuStudy/saveStuStudyRecord`
- **Query 参数**（原样取整数/字符串）：

| 参数 | 值 |
|---|---|
| `uuid` | `CASLOGC.uuid` |
| `courseId` | hike 课程 ID |
| `fileId` | 视频叶子节点 `file.id` |
| `studyTotalTime` | **本次增量秒数** = `played_time - prev_time` |
| `startWatchTime` | 上次已上报秒数 `prev_time` |
| `endWatchTime` | 本次累计秒数 `played_time` |
| `startDate` | 开始时间（ms）；源码在每次视频开始时 `int(time.time()*1000)` |
| `endDate` | 当前结束时间（ms） |
| `signature` | 下述 MD5 |

hikeQuery 还会自动加 `_ = int(time.time()*1000)`；签名函数只取 `uuid`、`courseId`、`fileId`、`studyTotalTime`、`startDate`、`endDate`、`endWatchTime`、`startWatchTime` 八个字段（`_` 不参与），所有字段转字符串后按以下顺序拼接：

```text
raw = "o6xpt3b#Qy$Z" + uuid + courseId + fileId + studyTotalTime
      + startDate + endDate + endWatchTime + startWatchTime + uuid
signature = md5(raw.encode()).hexdigest()
```

参考 [yhgeo `sign.py`:1-10](upstream/zhihuishu/yhgeo__fuckZHS/sign.py#L1-L10)、[DEVELOPMENT.md:377-388](upstream/zhihuishu/yhgeo__fuckZHS/DEVELOPMENT.md#L377-L388)、[fucker.py:1087-1136](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L1087-L1136)、[yatori `ZHSEncrypt.go`:153-181](upstream/zhihuishu/yatori-dev__yatori-go-core/api/zhihuishu/ZHSEncrypt.go#L153-L181)（同一盐、同一字段顺序）。fixture [`hike_save_record_request.json`](fixtures/zhihuishu/hike_save_record_request.json) 已含可复算的签名。

- **响应**：`{"status":200,"message":"OK","rt":<新的已观看进度秒数>}`；若 `rt is null`，源码当作失败抛异常。`status` 是业务状态（不是 HTTP 状态码）。
- **节奏**：yhgeo 实现每 `30 + randint(-5,5)` 秒上报一次（默认 `speed=1.25`，`end_thre=0.91`，见 [fucker.py:1002-1038](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L1002-L1038)）。应保证 `played_time <= totalTime`；跳转完成以 `studyTime >= totalTime` 或课程页面显示完成为准（该源码以 `0.91 * totalTime` 作为保守停止点）。
- **注意**：签名盐 `o6xpt3b#Qy$Z` 公开在源码中，属于前端混淆中的静态盐，不是用户密钥；它随前端改版可能变化。当前生效依据是 2026-10 的 `yhgeo/fuckZHS` 快照，Rust 适配器应允许配置该盐并做好签名失败检测。

### 4.4 polymas AI 智课进度上报（备用）

- 请求：`POST https://cloudapi.polymas.com/student-course/study/student/record/report`，JSON body：
  `{"startWatchTime":<int>,"endWatchTime":<int>,"startDate":"YYYY-MM-DD HH:MM:SS","endDate":"YYYY-MM-DD HH:MM:SS","studyTotalTime":<delta秒>,"courseId":<id>,"resourceId":"<nodeId>","clientType":"Windows","term":<termId>}`，头 `Authorization: <jt-cas>`。
- 响应 `data.completeRate`；源码每 30 秒或结束时上报（[yhgeo `fucker.py`:1302-1319,1359-1408](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L1302-L1319)）。
- 资源树：`.../student-course/study/student/resource/queryTree`（`libraryFolderId,classId,courseId,term`）；节点详情 `resource/detail` 返回 `duration,endWatchTime,isFinished,completePercentage`。

### 4.5 播放进度是服务端从 0 递增还是前端上报？

- **共享课**：进度=前端计算并上报的 `totalStudyTime/playTimes/watchPoint`，服务端按 `ewssw/sdsew` 验算并保存；客户端恢复播放时从 `queryStuyInfo.studyTotalTime` 续起，不是服务端独立计时。
- **hike**：进度=客户端累计 `endWatchTime` 与增量；服务端返回 `rt` 作为下次累加基准。
- **新形态 AI**：`studyRecord/study`、`report`、`completed` 均为前端触发；资源完成需要主动调 `completed`，不是自动读完即生效（eplayn 文档 [01:146](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/01-新形态课程-学习进度协议.md#L146)）。
- **polymas**：同理，`record/report` 的 `endWatchTime` 由客户端提供，响应返回 `completeRate`。

因此，Rust 适配器必须在开始学习前 GET 状态、从服务端已有进度续上，并在结束/每段后重新 GET 校验，而不能假设发送一次心跳就完成。

---

## 5. 纯 HTTP 客户端可行性结论

| 能力 | 结论 | 缺失/边界 |
|---|---|---|
| Cookie 手动导入 | **可行** | 必须带 `CASLOGC` + `jt-cas` 等完整 Cookie；只粘 `uuid` 无效。`jt-cas` 约 1 天过期，单点登录会踢掉旧会话。 |
| 二维码扫码登录 | **可行**（需用户手机扫码） | 纯 HTTP 生成/轮询二维码即可，无需浏览器；最后一次确认必须人工。 |
| 账号密码登录 | **不建议** | 需易盾滑块/设备指纹，`status=-4` 等；易盾是第三方 JS/WASM 风控，不在本项目范围。 |
| 获取共享课列表/章节/任务/状态 | **完全可行** | AES-CBC 硬编码 key/IV，参数全在源码；`onlineservice` 用 `date`、`studyservice` 用 `dateFormate` 要注意。 |
| 共享课心跳/81% 完成 | **完全可行** | EV 编码、watchPoint、token 均可 Rust 实现；需节流，遇 `-12` 停止。 |
| 共享课弹题 | **接口返回答案标记时可行** | eplayn 2026-09 实测 `questionOptions[].result=="1"`；若线上不再返回，则需人工/LLM/OCR，不应写死答案。 |
| hike 校内课 | **可行** | 纯 GET + MD5 静态盐；盐/字段若改版需更新。 |
| 新形态 AI 智慧课 | **部分可行/实验性** | AES 与端点明确；`XQJZXHIZ` 固定值、动态 `c/has` 请求格式、`study-report-completed` 的强依赖尚存不确定性；若头失效需浏览器 JS/WASM 或降级只读。 |
| polymas AI 智课 | **基本可行** | JSON + `Authorization: jt-cas`；需 `term/classId/libraryFolderId/resourceId` 逐级发现。 |
| 替代降级方案 | 可产品化 | Cookie 导入 + 共享课/hike 心跳 + 课程/任务只读；新形态课只读或“提示用户手动完成/交给浏览器”。遇 `-12` 提示用户在浏览器打开视频并暂停 Rust 自动任务。 |

**不需要**为共享课/hike 引入 headless 浏览器；**不应**在纯 HTTP 客户端里伪造/绕过易盾。对用户而言，最稳的工作流是“浏览器登录一次 → 复制完整 Cookie → Rust 客户端只跑共享课/hike”。

---

## 6. Rust 适配器推荐流程与伪代码

### 6.1 模块建议

```text
src/platform/zhihuishu/
  mod.rs        // PlatformAdapter 实现
  auth.rs       // Cookie 解析、CASLOGC/JWT exp、二维码登录(可选)
  crypto.rs     // AES-CBC/PKCS7、EV 编码、MD5（hike）、RSA 工具（仅 AI 实验）
  gateway.rs    // onlineservice / studyservice 加密封装与错误码枚举
  shared.rs     // 共享课 list → tasks → heartbeat → quiz
  hike.rs       // 校内课 tree → signed report
  ai.rs         // 新形态课（可选/实验，放 feature flag 后面）
```

依赖建议：`reqwest`（rustls 或 native-tls + 手动 Cookie 头）、`aes` + `cbc` + `base64`（或 `aes-cbc` crate）、`serde`/`serde_json`、`md-5`、`rand`、`url`、`thiserror`；不要依赖浏览器指纹库作为第一版前提。

### 6.2 错误模型

```rust
enum ZhsError {
    LoginRequired,          // 403 / CASLOGC 无法解析 / uuid 为空
    CaptchaRequired { code: i64, msg: String }, // -12，必须人工
    MultiPlay { msg: String },                  // -10
    StudyEnded { msg: String },                 // -9
    BadState { code: i64, msg: String },        // 422 / 未知业务码
    Network(reqwest::Error),
    Protocol { stage: &'static str, detail: String }, // 解密/解析/缺字段
}
```

**分支原则**：

- `-12` → 立即置 `paused_captcha`，不重试；UI 提示“在浏览器打开该视频、处理滑块、冷却 ≥ 5 分钟后手动恢复”。
- `-10` → 取消同一账号其他 Rust 播放任务，不自动重试。
- `-9` → 该课停止，提示时段结束。
- `403` 或列表返回 `未登录` → 清会话，提示重新扫码/粘 Cookie。
- `422` / 缺字段 → 记录 `stage`、`courseId`、`videoId`，不要盲目换字段重放。
- AES 解密失败/网关返回 HTML → 视为协议变更或登录失效，停止自动循环。

### 6.3 共享课主流程（可直接映射为 Rust async）

```rust
async fn run_shared_course(s: &ZhsSession, rac: &str) -> Result<(), ZhsError> {
    // 1) queryCourse + videolist + queryStuyInfo：3 次受 AES/VIDEO_KEY 保护的 POST
    let course = s.studyservice("learning/queryCourse", json!({"recruitAndCourseId": rac})).await?;
    ensure_code0(&course, "queryCourse")?;
    let recruit_id = course["data"]["recruitId"].as_i64().unwrap();
    let course_id  = course["data"]["courseInfo"]["courseId"].as_i64().unwrap();
    let study_status = course["data"].get("studyStatus").cloned().unwrap_or(json!("0"));

    let vids = s.studyservice("learning/videolist", json!({"recruitAndCourseId": rac})).await?;
    ensure_code0(&vids, "videolist")?;
    let (tasks, lesson_ids, small_ids) = flatten_video_list(&vids["data"]["videoChapterDtos"], &vids["data"]["courseId"])?;
    //   tasks: Vec<VideoTask { video_id, lesson_id, small_lesson_id, chapter_id, name, video_sec }>
    //   直接视频：small_lesson_id=0；lesson_ids 收集大节；small_ids 只收非 0 子节

    let st = s.studyservice("learning/queryStuyInfo",
        json!({"lessonIds": lesson_ids, "lessonVideoIds": small_ids, "recruitId": recruit_id})).await?;
    ensure_code0(&st, "queryStuyInfo")?;

    for v in tasks {
        let state = lookup_state(&st["data"], &v); // lv[str(small)] 优先，否则 lesson[str(lesson)]
        let mut study = state["studyTotalTime"].as_f64().unwrap_or(0.0);
        if state["watchState"] == 1 && study >= 0.81 * v.video_sec as f64 { continue; }

        // 2) 先拿弹题时间点，并据此把目标至少扩到最后一个弹题点
        let ptr = s.studyservice("popupAnswer/loadVideoPointerInfo",
            json!({"lessonId": v.lesson_id, "lessonVideoId": v.small_lesson_id,
                   "recruitId": recruit_id, "courseId": course_id})).await?;
        let pointers = ptr["data"]["questionPoint"].as_array().cloned().unwrap_or_default();

        // 3) 取 learningToken；有效期/续期规则未在源码明确，建议每次上报前如缺失/失效再取
        let note = s.studyservice("learning/prelearningNote",
            json!({"ccCourseId": course_id, "chapterId": v.chapter_id, "isApply": 1,
                   "lessonId": v.lesson_id, "lessonVideoId": v.small_lesson_id,
                   "recruitId": recruit_id, "videoId": v.video_id})).await?;
        let token_id = note["data"]["studiedLessonDto"]["id"].as_i64().ok_or(ProtocolErr)?;
        let zwsds = b64(token_id.to_string());

        // 4) 模拟播放：实际时钟推进，每 4.99s 增加 5*rate；每 1.99s 追加 watchPoint
        let mut wp = WatchPoint::new();           // ["0","1"]
        let mut play_delta = 0.0;
        let mut last_report = Instant::now();
        let target = target_secs(v.video_sec, &pointers); // >= 0.81*video_sec，且覆盖弹题
        let mut done_quiz = HashSet::new();
        while study < target {
            sleep_1_99s_with_phase().await;
            // 每 4.99s：study += 5*rate; play_delta += 5*rate;  clamp study <= video_sec
            wp.add(study); // floor(study/5)+2
            for q in &pointers {
                if study >= q.time_sec && !done_quiz.contains(&q.key()) {
                    match answer_quiz(s, &v, &course, recruit_id, q).await? {
                        QuizResult::Answered => { done_quiz.insert(q.key()); }
                        QuizResult::NoAnswerAvailable => return Err(ZhsError::Protocol{stage:"quiz", ..}),
                        QuizResult::Captcha(code) => return Err(ZhsError::CaptchaRequired{code, ..}),
                    }
                }
            }
            if last_report.elapsed() >= Duration::from_secs(300)
                || (study >= target && last_report.elapsed() >= Duration::from_secs(60)) {
                let ev = [recruit_id, v.lesson_id, v.small_lesson_id, v.video_id, v.chapter_id,
                          study_status.clone(), play_delta.round() as i64, study.round() as i64,
                          study.round() as i64, format!("{}zhs", s.uuid)];
                let payload = json!({"ewssw": wp.get(), "sdsew": ev_encode(&ev),
                                     "zwsds": zwsds, "courseId": course_id});
                let r = s.studyservice("learning/saveDatabaseIntervalTimeV2", payload).await?;
                match r["code"].as_i64().unwrap_or(-999) {
                    0 => { play_delta = 0.0; wp.reset(); last_report = Instant::now(); }
                    -12 => return Err(ZhsError::CaptchaRequired{ code:-12, msg: msg(&r) }),
                    -10 => return Err(ZhsError::MultiPlay{ msg: msg(&r) }),
                    -9  => return Err(ZhsError::StudyEnded{ msg: msg(&r) }),
                    403 => return Err(ZhsError::LoginRequired),
                    c   => return Err(ZhsError::BadState{ code:c, msg: msg(&r) }),
                }
            }
        }
        // 5) 完成后必须重拉 queryStuyInfo 验证 watchState==1；不把本地 81% 当最终成功
        let after = s.studyservice("learning/queryStuyInfo", ...).await?;
        verify_watch_state(&after, &v)?;
    }
    Ok(())
}
```

> `studyservice()` 内部：取 `t = now_secs * 1000`，payload 加 `dateFormate: t`，`secretStr = AES_CBC_PKCS7_B64(VIDEO_KEY, compact_json(payload))`，表单 `{"secretStr": secretStr, "dateFormate": t}`，`Content-Type: application/x-www-form-urlencoded`，显式 `Cookie`、`Origin/Referer: https://studyvideoh5.zhihuishu.com/`。成功判定 `code == 0`。  
> `answer_quiz()` 内：`load` 已有 pointer → `lessonPopupExam`（`lessonId,lessonVideoId,questionIds`）→ 取 `testQuestion`，收集 `questionOptions[].result=="1"` 的 `id` 拼逗号 → `saveLessonPopupExamSaveAnswer`（字段见 3.2）；成功 `code==0`。

### 6.4 新形态/校内课接入建议

- **先探测课程类型**：`queryShareCourseInfo` 有该课 → 共享课；`queryStudentAICourseList` 有该课 → 新形态 AI 实验；hike 页 URL/`getMyCourseList` 匹配 → hike；否则 polymas。
- **适配器 trait 可以统一为**：`list_courses()`, `list_tasks(course_ref)`, `resume_state(task)`, `report_progress(task, delta)`, `is_completed(task)`。不同子系统用不同 `CourseRef` 枚举，不要硬把所有 ID 塞进同一个结构。
- **hike**：`course_id` 或手动从 URL 获取；递归 tree，找 `dataType==3` 叶子；用 `studyTime` 续起，每 30s 调签名 GET；最后刷新 tree 看 `studyTime >= totalTime`（或保守阈值 `0.91` 对应实现）。
- **AI 新形态**：`course-basic` + `resources` 只读可先上线；心跳按 `study → report → completed`。`XQJZXHIZ` 放配置项（默认用捕获值，允许用户更新）；遇 `code != 200` 或 403 时标记“需网页完成/实验性失败”，不要循环重试。

---

## 7. 脱敏 fixture 与证据索引

### 7.1 fixture 清单

全部位于 [`fixtures/zhihuishu/`](fixtures/zhihuishu/README.md)，均为合成、可解析 JSON：

- 共享课：`share_courses_list.json`、`query_course.json`、`video_list.json`、`study_info.json`、`prelearning_note.json`、`popup_pointer_info.json`、`popup_exam_question.json`、`popup_exam_save_success.json`
- 心跳：`heartbeat_v2_request_decoded.json`、`heartbeat_v2_success.json`、`heartbeat_v2_error_captcha.json`、`heartbeat_v2_error_multi_play.json`、`heartbeat_v2_error_session.json`
- 其他：`ai_courses_list.json`、`hike_save_record_request.json`、`hike_save_record_success.json`、`hike_save_record_error.json`

### 7.2 关键来源行号索引（相对本目录）

| 主题 | 来源 |
|---|---|
| 共享课登录/二维码/Cookie 全景 | [eplayn `_共享课_登录.py`:4-69,94-125,128-229](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_登录.py#L4-L69) |
| 共享课加密/EV/请求头 | [eplayn `_共享课_视频.py`:37-145](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_视频.py#L37-L145) |
| 共享课任务发现/心跳/弹题 | [eplayn `_共享课_视频.py`:146-243](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_共享课_视频.py#L146-L243) |
| 共享课时序/排期/错误码 | [eplayn docs/04:1-247](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/04-共享课-视频与加密协议.md#L1-L247) |
| 课程总览（共享/AI） | [eplayn docs/05:1-97](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/05-课程总览协议.md#L1-L97)、[`_课程总览.py`:43-90](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_课程总览.py#L43-L90) |
| 新形态 AI 心跳/RSA/密钥 | [eplayn docs/01:1-259](upstream/zhihuishu/eplayn__zhihuishu-toolkit/docs/01-新形态课程-学习进度协议.md#L1-L259)、[`_新课程_学习进度.py`:45-90,128-221](upstream/zhihuishu/eplayn__zhihuishu-toolkit/internal/_新课程_学习进度.py#L45-L90) |
| hike 签名/上报/盐 | [yhgeo `sign.py`:1-10](upstream/zhihuishu/yhgeo__fuckZHS/sign.py#L1-L10)、[DEVELOPMENT.md:174-400](upstream/zhihuishu/yhgeo__fuckZHS/DEVELOPMENT.md#L174-L400)、[fucker.py:947-1136](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L947-L1136) |
| 共享课/弹题/错误码旧实现 | [yhgeo `fucker.py`:381-467,560-942](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L560-L942) |
| Bao-qing 早期 V2 参数 | [Bao-qing `Zhihuishu.py`:228-309,415-538,527-694](upstream/zhihuishu/Bao-qing__zhihuishu/Zhihuishu.py#L527-L694) |
| Go 移植/盐/EV | [yatori `ZHSEncrypt.go`:45-181](upstream/zhihuishu/yatori-dev__yatori-go-core/api/zhihuishu/ZHSEncrypt.go#L45-L181)、[`ZhiHuiShuApi.go`:50-118](upstream/zhihuishu/yatori-dev__yatori-go-core/api/zhihuishu/ZhiHuiShuApi.go#L50-L118) |
| polymas AI 智课 | [yhgeo `fucker.py`:1140-1408](upstream/zhihuishu/yhgeo__fuckZHS/fucker.py#L1140-L1408) |

### 7.3 确定 vs 不确定

**确定（高置信度）**

- 共享课主流程：`queryShareCourseInfo`（HOME_KEY、`date`）→ `queryCourse/videolist/queryStuyInfo`（VIDEO_KEY、`dateFormate`）→ `prelearningNote` → `saveDatabaseIntervalTimeV2`；AES-128-CBC/PKCS7/固定 IV；EV key `zzpttjd`；`code==0`；`watchState==1`/81% 阈值。
- 弹题接口路径、字段、`result=="1"`、提交字段来自 eplayn 2026 代码。
- 扫码接口路径与状态码、`pwd`/`oncePassword` 换票、`CASLOGC.uuid`、`jt-cas` 约 24h。
- hike 的 `saveStuStudyRecord` 参数与 MD5 盐、`studyresources` 树接口来自 2026 活跃 fork 和 yatori Go 代码互证。

**仍需线上账号复核（中/低置信度）**

- `onlineservice` 的 `date` vs `dateFormate` 兼容性：eplayn 与 Bao-qing 用 `date`，yhgeo 用 `dateFormate`；本报告优先 `date`，但建议第一次真实使用时抓一次包或加回退。
- `sdsew` 第 8 项：2026 JS 为数值播放位置；旧 fork 为 `HH:MM:SS`。两者历史可工作，但新版是否仍接受字符串未复测。
- 新形态 AI 的 `XQJZXHIZ` 是否跨账号/跨课程恒定；`c/has` 请求格式；`study` 与 `report` 是否必须按特定顺序配合 `completed`。eplayn 源码与文档有细节差异，已在 4.2 标出。
- `jt-cas` 精确过期时长（源码称约 24h）及服务端实际允许的 `dateFormate` 时钟偏差。
- polymas AI 智课对普通学生账号的可见性（源码样本可能有特定课程配置）。
- 2026-12-27 以后任何前端改版（含盐、密钥、接口版本）都可能使上述结论变化。

---

*文档结束。上游快照与 URL 见 [`upstream/zhihuishu/_sources.md`](upstream/zhihuishu/_sources.md)。*
