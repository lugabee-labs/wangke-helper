# Third-Party Notices / 第三方依赖声明

`wangke.exe` 由下列开源 Rust crate 静态链接而成。完整依赖树与精确版本见仓库 `Cargo.lock`；各 crate 的许可证文本可在 crates.io / 对应仓库查阅。以下按直接依赖列出（均为与本项目兼容的宽松许可证）：

| Crate | 用途 | 许可证 |
|---|---|---|
| eframe / egui 0.29 | 桌面 GUI 与即时模式控件 | MIT / Apache-2.0 |
| reqwest 0.12（blocking, native-tls） | HTTP 客户端；Windows 上 native-tls 使用系统 SChannel | MIT / Apache-2.0 |
| scraper 0.21（html5ever） | HTML 解析 | MIT / Apache-2.0 |
| serde / serde_json | 配置、进度、协议 JSON | MIT / Apache-2.0 |
| aes / cbc / cipher | 智慧树 AES-128-CBC 加密 | MIT / Apache-2.0 |
| base64 | Base64 编码 | MIT / Apache-2.0 |
| md-5 (`md5`) | 学习通 enc 签名 | MIT / Apache-2.0 |
| regex | 链接与错误消息解析 | MIT / Apache-2.0 |
| rand 0.8 | 页面随机后缀/ID 生成 | MIT / Apache-2.0 |
| chrono | 时间日期处理 | MIT / Apache-2.0 |
| url / serde_urlencoded / percent-encoding | URL 与表单编码 | MIT / Apache-2.0 |
| thiserror | 错误类型派生 | MIT / Apache-2.0 |

`egui` 默认字体、Windows 系统字体（msyh.ttc / simhei.ttf 等）不随包分发；程序运行时从本机系统字体目录加载中文字体。

本项目为独立实现，与超星学习通、智慧树、雨课堂官方无关联，也未获其背书。协议取证资料来自公开开源项目（见 `docs/research/upstream/*/_sources.md`），仅作互操作性研究记录，不包含在发布 zip 内。
