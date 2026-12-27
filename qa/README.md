# QA 脚本说明

- `pe_imports.py`：读取 PE 导入表，确认发布 exe 为 x64 且只依赖 Windows 系统 DLL（静态 CRT，无 VCRUNTIME/MSVCP/ucrtbase 动态依赖）。用法：`python qa/pe_imports.py dist/win64/wangke.exe`。
- 三个平台协议回放测试位于 `crates/wk-core/tests/`：`chaoxing_mock.rs`、`yuketang_mock.rs`、`zhihuishu_mock.rs`；公共本地 mock HTTP 服务在 `tests/common/mod.rs`（127.0.0.1 随机端口，不访问外网）。
- 完整测试结果与发布验收记录见 `docs/QA.md`。
