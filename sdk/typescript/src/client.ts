/**
 * soxbot agent-core RPC 参考客户端（Issue #172 T3 · AC-2）
 *
 * **依据文档实现**：docs/schema/protocol/（README 生命周期 + messages.md 逐条语义 + errors.md
 * 错误码/时序）——不读 soxbot 源码能写通即文档验收标准（AC-4）。实现中凡语义出处均标注文档锚点。
 *
 * 最小面：connect / onEvent / request / steer / abort / close。
 * 传输：UDS + 帧格式 `[u32 BE length][protobuf payload]`（README §1）。
 * 依赖：protobufjs 运行时（动态加载 proto/ 原文件，零生成物）。
 *
 * **两面分流**（README §3）：`seq==0` ⇒ 请求-响应配对；`seq>0` ⇒ 事件流（单调自校验）。
 */
import * as net from "node:net";
import * as path from "node:path";
import * as protobuf from "protobufjs";

  /** 事件帧的轻量投影（文档 messages.md 各成员语义的承载形态）。 */
  export interface SoxBotEvent {
    /** 事件流单调序号（严格 +1，起于 1）。 */
    seq: number;
    /** oneof 成员名（如 "RunStateChanged" / "QueueUpdated" / "Error"）。 */
    kind: string;
    /** 解码后的消息体（字段名 = .proto snake_case）。 */
    message: Record<string, unknown>;
  }

  /** 请求-响应面应答（成功 = 对应应答体；失败 = Error 帧——README §3）。 */
  export interface SoxBotResponse {
    kind: string;
    message: Record<string, unknown>;
  }

/** 错误帧投影（errors.md 逐值语义）。 */
export class SoxBotRpcError extends Error {
  constructor(
    public readonly code: number | null, // optional: null = 未设置 ⇒ 协议错误（不得按真实码处理）
    public readonly codeName: string | null,
    message: string,
    public readonly detail: string,
  ) {
    super(`soxbot rpc error [${codeName ?? "UNSET"}]: ${message}`);
  }
}

const MAX_FRAME_BYTES = 4 * 1024 * 1024; // README §1（4 MiB 定值）

/** 解码投影：protobufjs 8 的 `toObject` **恒输出驼峰键**(实测 defaults/keepCase/json 均不保留
 *  proto 原名)——对外契约要求字段名 = .proto 原名(snake_case,与 messages.md 文档同形)，
 *  故在投影层显式递归转键。optional 缺失字段经 `defaults:false` 保持不出现。 */
const TO_OBJECT_OPTS: protobuf.IConversionOptions = { defaults: false };

function toSnakeKeys(v: unknown): unknown {
  if (Array.isArray(v)) return v.map(toSnakeKeys);
  if (v !== null && typeof v === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, val] of Object.entries(v as Record<string, unknown>)) {
      out[toSnakeCase(k)] = toSnakeKeys(val);
    }
    return out;
  }
  return v;
}

/** 队列深度快照（QueueUpdated 回执的机器判定真值——errors.md 队列时序）。 */
export interface QueueDepth {
  steerDepth: number;
  followUpDepth: number;
  action: string;
  sessionId: string;
}

export class SoxBotClient {
  private socket!: net.Socket;
  private root!: protobuf.Root;
  private Envelope!: protobuf.Type;
  private rxbuf = Buffer.alloc(0);
  private nextEventSeq = 1; // 文档 §2：事件流 seq 严格 +1，起点 1
  private pendingResps: Array<(r: SoxBotResponse) => void> = [];
  private pendingErrors: Array<(r: SoxBotResponse) => void> = [];
  private eventListeners: Array<(e: SoxBotEvent) => void> = [];
  private seqGap: ((expected: number, got: number) => void) | null = null;

  /**
   * 连接并握手（文档 §2 生命周期：connect ⇒ Handshake ⇒ HandshakeAck；degraded 必伴随 Warning）。
   *
   * @param socketPath UDS 路径（`$SOXBOT_HOME/runtime.sock`）
   * @param protoDir   proto 文件目录（仓库内 `proto/soxbot/v1`；参考实现直接读原文件）
   */
  static async connect(socketPath: string, protoDir?: string): Promise<SoxBotClient> {
    const c = new SoxBotClient();
    // 默认 = 仓库 proto/ 根（protobufjs 以 import 语句解析相对路径——
    // envelope.proto 内 `import "soxbot/v1/*.proto"` ⇒ 根必须是 proto/）。
    const dir = protoDir ?? path.join("proto");
    // 动态加载 .proto——依赖 IDL 真相源本身，不引入生成物（README §5 变更流程同源）。
    // ★ resolvePath 覆盖：全部 import 相对 proto/ 根解析（等价 `protoc --proto_path=proto`）——
    //   protobufjs 缺省把 import 相对「引用文件所在目录」解析，会得到 soxbot/v1/soxbot/v1/ 双重拼接。
    c.root = new protobuf.Root();
    c.root.resolvePath = (origin: string, target: string): string =>
      path.isAbsolute(target) ? target : path.join(dir, target);
    await c.root.load(path.join(dir, "soxbot", "v1", "envelope.proto"));
    c.Envelope = c.root.lookupType("soxbot.v1.Envelope");

    await new Promise<void>((res, rej) => {
      c.socket = net.createConnection(socketPath);
      c.socket.once("connect", res);
      c.socket.once("error", rej);
    });
    c.socket.on("data", (chunk) => c.onData(chunk as Buffer));

    // 握手（client.proto Handshake：protocol_version + capabilities + client_id）。
    // ★ protobufjs 编码面键名 = JS 属性名（驼峰）：`create` 对 snake_case 键**静默丢弃**
    //   （未知属性不报错——实测 wire hex 只有 capabilities 落地；oneof 成员键同理，
    //   snake_case 成员键 ⇒ 0 字节空帧 ⇒ 服务端 EmptyFrame 致命关连接）。
    // 解码面统一经 toSnakeKeys 投影回 proto 原名（snake_case），对外接口保持 IDL 同形。
    const ack = await c.request("handshake", {
      protocolVersion: "1.0",
      capabilities: ["protocol.v1"],
      clientId: "ts-reference-client",
    });
    if (ack.kind === "HandshakeRejected") {
      const m = ack.message as Record<string, unknown>;
      throw new Error(`handshake rejected: ${m["code_name"]} ${m["hint"]}`);
    }
    return c;
  }

  /** 事件流订阅（H→C 事件面；每次回调一条）。 */
  onEvent(fn: (e: SoxBotEvent) => void): void {
    this.eventListeners.push(fn);
  }

  /** 事件流单调缺口守卫（文档 §2：缺口可机械检出）。返回监听器供冒烟断言用。 */
  onSeqGap(fn: (expected: number, got: number) => void): void {
    this.seqGap = fn;
  }

  /** 编码面键名 = protobufjs JS 属性名（camelCase）；解码面 toSnakeKeys 统一转回 proto 原名。
 *  ★ 调用方传入的 fields 键必须是 **camelCase**（snake_case 键被 create 静默丢弃 ⇒ 空帧/缺字段，
 *  两种实测故障形态：oneof 键 snake ⇒ 0 字节空帧 ⇒ 服务端 EmptyFrame 致命关连接；字段键 snake
 *  ⇒ 字段缺失 ⇒ 服务端 DECODE_ERROR）。 */
  /** 通用请求：一请求恰好一应答（README §3 无多路复用）；Error ⇒ 抛 SoxBotRpcError。 */
  async request(member: string, fields: Record<string, unknown>): Promise<SoxBotResponse> {
    // oneof 成员键用 **camelCase**（protobufjs create 的 JS 属性名口径——snake_case 键被
    // 静默丢弃 ⇒ 编码出 0 字节空帧 ⇒ 服务端 EmptyFrame 致命关连接，客户端永等——实测实锤）。
    // 成员内字段同 camelCase；解码面 toSnakeKeys 统一转回 proto 原名（对外 snake_case）。
    const env = this.Envelope.create({
      seq: 0, // 客户端请求恒 0（envelope.proto 注释）
      [member]: fields,
    });
    const payload = this.Envelope.encode(env).finish();
    await this.writeFrame(payload);

    // 配对：seq==0 的下一帧即本请求应答（一请求一应答）。
    return await new Promise<SoxBotResponse>((resolve, reject) => {
      this.pendingResps.push((r) => {
        if (r.kind === "Error") {
          const m = r.message as Record<string, unknown>;
          const code = m["code"] ?? null; // optional 缺失 = null（errors.md：None ⇒ 协议错误）
          const codeNum = typeof code === "number" ? code : null;
          reject(
            new SoxBotRpcError(
              codeNum,
              errorCodeName(codeNum), // Error 帧无 code_name 字段——由 ErrorCode 枚举映射（errors.md）
              String(m["message"] ?? ""),
              String(m["detail"] ?? ""),
            ),
          );
        } else {
          resolve(r);
        }
      });
    });
  }

  /** 运行中插话（messages.md RunSteer：空 run_id ⇒ 当前活动 run；无活动 run ⇒ 回落排队）。 */
  async steer(runId: string, text: string): Promise<QueueDepth> {
    // 编码面字段键 = camelCase（同 oneof 成员键——create 对 snake_case 键静默丢弃）。
    const r = await this.request("runSteer", { runId, text });
    // 成功路径 = 事件流面 QueueUpdated 回执（errors.md 队列时序）。
    return depthOf(r);
  }

  /** 排队消息（messages.md RunFollowUp：run 结束后队首开启下一 run）。 */
  async followUp(sessionId: string, text: string): Promise<QueueDepth> {
    const r = await this.request("runFollowUp", { sessionId, text });
    return depthOf(r);
  }

  /** 取消（messages.md RunCancel；当前版本 UNSUPPORTED——T12 欠账，文档如实登记）。 */
  async abort(runId: string): Promise<void> {
    await this.request("runCancel", { runId });
  }

  /** 会话状态快照（messages.md GetState ⇒ StateSnapshot）。 */
  async getState(sessionId: string): Promise<Record<string, unknown>> {
    return (await this.request("getState", { sessionId })).message;
  }

  /** journal 消息分页（messages.md GetMessages ⇒ MessagePage；游标 = journal seq）。 */
  async getMessages(sessionId: string, afterSeq = 0, limit = 100): Promise<Record<string, unknown>> {
    return (await this.request("getMessages", { sessionId, afterSeq, limit })).message;
  }

  close(): void {
    this.socket.end();
  }

  // ── 内部：帧读写与分流 ──

  private writeFrame(payload: Uint8Array): Promise<void> {
    const head = Buffer.alloc(4);
    head.writeUInt32BE(payload.length, 0);
    return new Promise((res, rej) =>
      this.socket.write(Buffer.concat([head, Buffer.from(payload)]), (err) => (err ? rej(err) : res())),
    );
  }

  private onData(chunk: Buffer): void {
    this.rxbuf = Buffer.concat([this.rxbuf, chunk]);
    for (;;) {
      if (this.rxbuf.length < 4) return;
      const len = this.rxbuf.readUInt32BE(0);
      if (len > MAX_FRAME_BYTES) {
        this.failFast("FRAME_TOO_LARGE", len); // errors.md：致命 ⇒ 关连接
        return;
      }
      if (this.rxbuf.length < 4 + len) return;
      const payload = this.rxbuf.subarray(4, 4 + len);
      this.rxbuf = this.rxbuf.subarray(4 + len);
      // ★ toObject 投影 + toSnakeKeys：对外恒 proto 原名（snake_case，与 messages.md 同形）；
      //   defaults:false ⇒ optional 缺失字段不出现，errors.md「None ⇒ 协议错误」语义可判。
      // ★★ protobufjs toObject 的 oneof 是**顶层属性**（`{ seq, handshakeAck: {...} }`）——
      //   没有 `body` 包裹层（实测 wire hex + probe7 实锤）；用 Envelope 的 oneof 声明
      //   逐成员摘出唯一已设成员，构造文档语义的 `body` 视图。
      const flat = toSnakeKeys(
        this.Envelope.toObject(this.Envelope.decode(payload), TO_OBJECT_OPTS),
      ) as Record<string, unknown>;
      // oneof 成员名（protobufjs `oneofsByName.body.fieldsArray`——camelCase JS 名）。
      const oneofMembers =
        (this.Envelope as unknown as {
          oneofs?: Record<string, { fieldsArray?: Array<{ name: string }> }>;
        }).oneofs?.["body"]?.fieldsArray?.map((f) => f.name) ?? [];
      let body: Record<string, Record<string, unknown>> | null = null;
      for (const member of oneofMembers) {
        const snakeName = toSnakeCase(member);
        if (flat[snakeName] !== undefined) {
          body = { [snakeName]: flat[snakeName] as Record<string, unknown> };
          break; // oneof 恰一成员已设
        }
      }
      this.dispatch({
        seq: typeof flat["seq"] === "number" ? (flat["seq"] as number) : 0,
        body,
      });
    }
  }

  private dispatch(env: { seq: number; body?: Record<string, Record<string, unknown>> | null }): void {
    const body = env.body;
    const snakeKind = body && Object.keys(body).length > 0 ? Object.keys(body)[0] : null;
    if (!snakeKind) {
      // README §5：未知成员（body 未设置）⇒ 忽略该帧并继续（oneof 无兜底成员语义）。
      return;
    }
    // kind 对外 = proto message 名（PascalCase，与 messages.md `### <成员名>` 锚点同形）：
    // snake field 名 → Pascal（handshake_ack ⇒ HandshakeAck）。
    const kind = toPascalCase(snakeKind);
    const message: Record<string, unknown> = (body && snakeKind ? body[snakeKind] : {}) ?? {};
    if (env.seq === 0) {
      // 请求-响应面（README §3）。
      const waiter = this.pendingResps.shift();
      if (waiter) waiter({ kind, message });
      return;
    }
    // 事件流面：单调校验（严格 +1）。
    if (env.seq !== this.nextEventSeq) {
      if (this.seqGap) this.seqGap(this.nextEventSeq, env.seq);
    }
    this.nextEventSeq = env.seq + 1;
    // 供集成方按文档消费（QueueUpdated 深度、RunStateChanged 状态机等）。
    for (const fn of this.eventListeners) fn({ seq: env.seq, kind, message });
  }

  /** 致命帧错误处置（errors.md：EMPTY/TOO_LARGE/TRUNCATED/版本类 ⇒ 关连接）。 */
  private failFast(reason: string, detail: number): void {
    this.socket.destroy();
    throw new Error(`fatal frame error: ${reason} (${detail})`);
  }
}

function depthOf(r: SoxBotResponse): QueueDepth {
  // 成功路径应为 QueueUpdated（服务端回执——文档 messages.md QueueUpdated）。
  if (r.kind !== "QueueUpdated") {
    throw new Error(`expected QueueUpdated ack, got ${r.kind}`);
  }
  return {
    steerDepth: Number(r.message["steer_depth"] ?? 0),
    followUpDepth: Number(r.message["follow_up_depth"] ?? 0),
    action: String(r.message["action"] ?? ""),
    sessionId: String(r.message["session_id"] ?? ""),
  };
}

function toSnakeCase(member: string): string {
  return member.replace(/[A-Z]/g, (ch) => `_${ch.toLowerCase()}`);
}

/** snake field 名 → Pascal message 名（handshake_ack ⇒ HandshakeAck；与 messages.md 锚点同形）。 */
function toPascalCase(field: string): string {
  return field
    .split("_")
    .map((part) => (part ? part[0]!.toUpperCase() + part.slice(1) : part))
    .join("");
}

/** ErrorCode 数字 → errors.md 枚举名（UNSUPPORTED=6 等；未知值原样数字串）。 */
const ERROR_CODE_NAMES: Record<number, string> = {
  0: "EMPTY_FRAME",
  1: "FRAME_TOO_LARGE",
  2: "TRUNCATED_FRAME",
  3: "DECODE_ERROR",
  4: "PROTOCOL_VERSION_MALFORMED",
  5: "PROTOCOL_VERSION_MISMATCH",
  6: "UNSUPPORTED",
  7: "NOT_FOUND",
};

function errorCodeName(code: number | null): string | null {
  return code === null ? null : (ERROR_CODE_NAMES[code] ?? `CODE_${code}`);
}
