# soxbot RPC 参考客户端（TypeScript）

> Issue #172 T3 · **依据文档实现**：`docs/schema/protocol/`（README 生命周期 + `messages.md`
> 逐条语义 + `errors.md` 错误码/时序）——不读 soxbot 源码能写通即文档验收标准（AC-4）。

## 定位

「agent core 集成到其他应用」的**最小参考实现**：集成方以本目录为起点，拷贝改造成自己宿主的
客户端层。零生成物、零构建产物——运行时动态加载 `proto/soxbot/v1/*.proto`（IDL 唯一真源），
与 `scripts/check-protocol-docs.sh` 的文档锚点同源。

## 最小面

```ts
const c = await SoxBotClient.connect("/path/to/runtime.sock", "proto");
c.onEvent((e) => console.log(e.kind, e.message)); // 事件流（seq 单调自校验）
const snap = await c.getState("<session-id>");     // 请求-响应面
const depth = await c.steer("", "插话");            // ⇒ QueueUpdated
await c.abort("<run-id>");                          // ⇒ Error(UNSUPPORTED)（T12 前边界）
c.close();
```

| API | 语义锚点 |
| --- | --- |
| `connect(socketPath, protoDir)` | README §2 生命周期（Handshake ⇒ HandshakeAck；degraded 必伴随 Warning） |
| `onEvent` / `onSeqGap` | README §3 两面分流（`seq>0` 事件流，严格 +1） |
| `request(member, fields)` | README §3 请求-响应面（一请求一应答；`Error` ⇒ `SoxBotRpcError`） |
| `steer` / `followUp` / `abort` / `getState` / `getMessages` | messages.md 对应成员章节 |

## 当前版本边界（与 README §3 同步）

run 驱动未接线（T12）：`run` / `abort` 的成功路径未开——`abort` 恒回结构化
`Error(UNSUPPORTED)`（连接继续）；`SessionCreate` / `SessionList` / `SessionGet` 同。
**已可用**：队列族（steer / follow_up / queue_clear）+ 状态读取族
（get_state / get_messages / fork / tree / import / model/thinking 切换）。

## 踩坑实录（protobufjs 8 编解码口径，参考实现者必读）

1. **编码面键名 = JS 属性名（camelCase）**：`Envelope.create` / 字段键对 snake_case
   **静默丢弃**。两种实测故障形态：
   - oneof 成员键 snake ⇒ 编码出 **0 字节空帧** ⇒ 服务端 EmptyFrame **致命关连接**，客户端永等；
   - 字段键 snake ⇒ 字段缺失 ⇒ 服务端 `DECODE_ERROR`。
2. **解码面 `toObject` 恒输出驼峰键**（`defaults` / `keepCase` / `json` 均不保留 proto 原名）；
   oneof 是**顶层属性**（`{ seq, handshakeAck: {...} }`），没有 `body` 包裹层——须经
   `Envelope.oneofs["body"].fieldsArray` 摘出唯一已设成员。
3. 参考实现的选择：编码侧用 camelCase（protobufjs 原生），解码侧 `toSnakeKeys` 递归转回
   proto 原名——**对外契约恒 snake_case**（与 messages.md 字段名同形）；`kind` 对外恒
   PascalCase message 名（与 messages.md `### <成员名>` 锚点同形）。

## 运行

```bash
npm install        # 依赖：protobufjs 运行时 + tsx/typescript（dev）
npm run typecheck  # tsc --noEmit
npm run smoke      # AC-2 冒烟：自带隔离宿主（cargo example smoke-host）+ 全消息族闭环
```

冒烟宿主 = `crates/runtime/examples/smoke-host.rs`（生产同源 `serve_until`；CLI daemon
接线属 T12——冒烟不伪造「CLI 起的 daemon」，缺口如实登记）。
