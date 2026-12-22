import OpenAI from "openai";
import Anthropic from "@anthropic-ai/sdk";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const config = JSON.parse(readFileSync(0, "utf8"));
const port = Number(config.port);
if (!Number.isInteger(port) || port < 1 || port > 65535) throw Error("bad port");
const chat = config.api === "chat";
const base = "http://127.0.0.1:" + port;
const url = base + (chat ? "/v1/chat/completions" : "/v1/messages");
const pkg = chat ? "openai" : "@anthropic-ai/sdk";
const root = dirname(createRequire(import.meta.url).resolve(pkg));
const version = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
const taps: unknown[] = [];
const options = {
  apiKey: "dummy",
  timeout: 10000,
  maxRetries: 0,
  fetch: async (target: RequestInfo | URL, init?: RequestInit) => {
    const actual = target instanceof Request ? target.url : String(target);
    if (actual !== url) throw Error("unexpected SDK target");
    const request = new Request(target, { ...init, redirect: "error" });
    if (request.method !== "POST") throw Error("unexpected method");
    const messages = (await request.clone().json()).messages;
    const response = await fetch(request);
    taps.push({
      raw: await response.clone().text(),
      messages,
      status: response.status,
      request_id: response.headers.get("x-request-id"),
    });
    return response;
  },
};
const openai = new OpenAI({ ...options, baseURL: base + "/v1" });
const anthropic = new Anthropic({ ...options, baseURL: base });
const turns = new Map<boolean, { history: unknown[], key: string }>();
for (const test of config.cases) {
  const { stream, ...req } = test.request;
  if (test.name === "result") {
    const { history, key } = turns.get(stream)!;
    const result = req.messages.slice(2);
    if (chat) result[0].tool_call_id = key;
    else result[0].content[0].tool_use_id = key;
    req.messages = [...history, ...result];
  }
  let final, error;
  const events: unknown[] = [];
  try {
    if (chat) {
      if (stream) {
        const run = openai.chat.completions.stream(req);
        run.on("chunk", c => events.push(structuredClone(c)));
        final = await run.finalChatCompletion();
      } else {
        final = await openai.chat.completions.create({ ...req, stream: false });
      }
      if (test.name === "tool") {
        const { role, content, tool_calls } = final.choices[0]!.message;
        const key = tool_calls![0]!.id;
        turns.set(stream, { history: [...req.messages, { role, content, tool_calls }], key });
      }
    } else {
      if (stream) {
        const run = anthropic.messages.stream(req);
        run.on("streamEvent", e => events.push(structuredClone(e)));
        final = await run.finalMessage();
      } else {
        final = await anthropic.messages.create({ ...req, stream: false });
      }
      if (test.name === "tool") {
        const call = final.content.find(b => b.type === "tool_use");
        if (!call || call.type !== "tool_use") throw Error("no tool");
        const assistant = { role: final.role, content: final.content };
        turns.set(stream, { history: [...req.messages, assistant], key: call.id });
      }
    }
  } catch (e) {
    if (!(e instanceof OpenAI.APIError || e instanceof Anthropic.APIError)) throw e;
    error = { status: e.status, type: e.constructor.name };
  }
  if (taps.length !== 1) throw Error("missing response or unexpected retry");
  console.log(JSON.stringify({ id: test.id, version, events, final, error, ...(taps.pop() as object) }));
}
