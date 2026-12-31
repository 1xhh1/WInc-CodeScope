# CodeScope 1.7.2 验收记录

2026 年 12 月 31 日，Windows x64，Winc 0.4.0。

## 本版改动

- 调用图支持调用点宏展开。函数体中的 `SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1()` 等宏若在头文件中定义为 `SuspendAllInterrupts()` 或其他函数调用，会将真实目标函数作为调用边加入调用图，同时保留原宏关系。
- 索引构建阶段读取工作区头文件并展开调用点宏，合成调用位置保留宏调用所在行和列，跨文件调用者可在「谁调用它」中看到；打开文件中的未保存内容也会实时展开。
- 修改头文件后增量索引会自动重新解析源码以刷新宏展开；编辑器、调用明细、路径和入口追踪复用同一份展开调用。

## 本地验证

- 完整 `build.ps1`：Rust 单元测试、格式、Clippy、Winc 0.4.0 双版本插件检查及全部 smoke 通过。
- 新增单元测试覆盖 `SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1()`、普通函数调用宏、头文件宏定义、C/C++ 跨文件调用者。
- `research_smoke.py` 增加真实工作区头文件 `# define SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1() SuspendAllInterrupts()` 场景，确认调用者 `RunTenMs` 与跨文件 `RunRemote` 都进入调用图。
- 发布归档与双 Git 渠道校验见后续构建记录。
