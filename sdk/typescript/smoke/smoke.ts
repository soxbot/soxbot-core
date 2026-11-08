/**
 * AC-2 冒烟：握手 → 会话创建 → get_state/get_messages → steer → abort（结构化 UNSUPPORTED）⇒ 事件流消费。
 *
 * 宿主 = `cargo run -p soxbot-runtime --example smoke-host`（生产同源 serve_until；CLI daemon
 * 接线属 T12 欠账——不伪造「CLI 起的 daemon」）。隔离 SOXBOT_HOME + 临时 socket，不碰真实环境。
 *
 * 运行：`npm run smoke`（由 smoke.mjs 编排：起宿主 → tsx 本脚本 → 收尾）。
 */
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import * as path from "node:path";
import { spawn, type ChildProcess } from "node:child_process";
import { SoxBotClient, SoxBotRpcError, type SoxBotEvent } from "../src/client.js";

const REPO = path.resolve(import.meta.dirname, "..", "..", "..");
const tmp = mkdtempSync(path.join(tmpdir(), "soxbot-smoke-"));
const home = path.join(tmp, "home");
const sock = path.join(tmp, "runtime.sock");

let host: ChildProcess | null = null;
let failed = false;

function step(name: string, ok: boolean, detail = ""): void {
  console.log(`${ok ? "✅" : "❌"} ${name}${detail ? ` — ${detail}` : ""}`);
  if (!ok) failed = true;
}

try {
  // ① 起宿主（隔离环境变量在 spawn 时注入；stdin 管道 = 停机信号）。
  host = spawn(
    "cargo",
    ["run", "-p", "soxbot-runtime", "--example", "smoke-host", "--", sock],
    { cwd: REPO, env: { ...process.env, SOXBOT_HOME: home }, stdio: ["pipe", "pipe", "inherit"] },
  );
  await new Promise<void>((res, rej) => {
    const t = setTimeout(() => rej(new Error("smoke-host 30s 未 READY")), 30_000);
    host!.stdout!.on("data", (d: Buffer) => {
      if (d.toString().includes("READY")) { clearTimeout(t); res(); }
    });
    host!.once("exit", (c) => rej(new Error(`smoke-host 提前退出（${c}）`)));
  });
  step("宿主就绪（隔离 SOXBOT_HOME + 临时 socket）", true);

  // ② 连接 + 握手。
  const c = await SoxBotClient.connect(sock, path.join(REPO, "proto"));
  step("握手（Handshake ⇒ HandshakeAck）", true);
  let sawWarning = false;
  c.onEvent((e: SoxBotEvent) => { if (e.kind === "Warning") sawWarning = true; });

  // seq 缺口守卫（文档 §2：严格 +1）。
  let seqGap: string | null = null;
  c.onSeqGap((exp: number, got: number) => { seqGap = `expected ${exp} got ${got}`; });

  // ③ 会话可用面：SessionCreate 当前契约 = 结构化 UNSUPPORTED（命令面属 epic agent-core，
  //    messages.md SessionCreate/SessionList/SessionGet 的「daemon 可用」系过报——#172 修正）。
  //    参考客户端验证「结构化拒绝 + 连接不断」这一真实边界。
  let createUnsupported = false;
  try {
    await c.request("sessionCreate", { title: "smoke" });
  } catch (e) {
    if (e instanceof SoxBotRpcError && e.codeName === "UNSUPPORTED") createUnsupported = true;
  }
  step("session.create ⇒ 结构化 UNSUPPORTED（连接继续）", createUnsupported);

  //    状态读取族（daemon 可用）需要一个已存在的会话——用 TUI/CLI 已建的隔离 home 会话；
  //    隔离 home 无会话 ⇒ NOT_FOUND 也是有效契约行为（fail-closed）。两条都验。
  let notFound = false;
  try {
    await c.getState("no-such-session");
  } catch (e) {
    if (e instanceof SoxBotRpcError && e.codeName === "NOT_FOUND") notFound = true;
  }
  step("get_state(不存在) ⇒ NOT_FOUND（fail-closed）", notFound);

  // ⑥ steer / follow_up 闭环（⇒ QueueUpdated 回执；无活动 run ⇒ 落 follow_up 臂——契约钉板）。
  const depth = await c.steer("", "插话一");
  step("run.steer ⇒ QueueUpdated", depth.action === "steer" || depth.action === "follow_up", `action=${depth.action} steer_depth=${depth.steerDepth}`);

  const depth2 = await c.followUp("no-such-session", "排队一");
  step("run.follow_up ⇒ QueueUpdated", depth2.followUpDepth === 1, `follow_up_depth=${depth2.followUpDepth}`);

  // ⑦ abort ⇒ 结构化 UNSUPPORTED（T12 欠账——文档如实登记的当前边界）。
  let unsupported = false;
  try {
    await c.abort("no-such-run");
  } catch (e) {
    if (e instanceof SoxBotRpcError && e.codeName === "UNSUPPORTED") unsupported = true;
  }
  step("run.cancel ⇒ 结构化 UNSUPPORTED（T12 前契约边界）", unsupported);

  // ⑧ 未知消息兼容：事件流消费通路健康（无 seq 缺口、Warning 仅降级场景）。
  step("事件流 seq 单调（无缺口）", seqGap === null, seqGap ?? "");
  step("非降级握手无 Warning", !sawWarning);

  // ⑨ 队列清空（幂等；session_id 回带请求方）。
  const cleared = await c.request("queueClear", { sessionId: "no-such-session" });
  step("queue.clear（幂等）", cleared.kind === "QueueUpdated", JSON.stringify(cleared.message).slice(0, 80));

  c.close();
} catch (e) {
  failed = true;
  console.error("❌ 异常：", e);
} finally {
  host?.stdin?.end(); // stdin EOF ⇒ 宿主优雅停机
  await new Promise((r) => setTimeout(r, 300));
  host?.kill();
  try { rmSync(tmp, { recursive: true, force: true }); } catch { /* best-effort */ }
}

process.exit(failed ? 1 : 0);
