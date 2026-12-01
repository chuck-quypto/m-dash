const http = require("node:http");
const zlib = require("node:zlib");
const { listen, env } = require("./m-dash-usage-relay.json");
const local = new URL(listen);

// Only these OTLP attributes leave the cloud VM. Prompts, tool data, email addresses and any
// future telemetry fields are dropped here, before the relay sees the request.
const RESOURCE = ["service.name"];
const RECORD = [
  "event.name", "event.timestamp", "user.account_uuid", "organization.id", "request_id",
  "input_tokens", "output_tokens", "cache_read_tokens", "cache_creation_tokens",
  "cost_usd", "cost_usd_micros", "model", "effort", "speed", "query_source", "agent_id",
];
const SERVICES = ["claude-code", "claude-code-desktop"];
const list = value => (Array.isArray(value) ? value : []);
const keep = (attributes, names) => list(attributes).filter(item => names.includes(item?.key))
  .map(({ key, value }) => {
    const scalar = {};
    for (const type of ["stringValue", "intValue", "doubleValue"]) {
      if (["string", "number"].includes(typeof value?.[type])) scalar[type] = value[type];
    }
    return { key, value: scalar };
  });
const named = (attributes, name) => list(attributes).find(item => item?.key === name)?.value?.stringValue;

// Rebuilds the payload with only Claude api_request records and their accounting attributes.
function accounting(payload) {
  const resourceLogs = [];
  for (const resource of list(payload?.resourceLogs)) {
    if (!SERVICES.includes(named(resource?.resource?.attributes, "service.name"))) continue;
    const logRecords = [];
    for (const scope of list(resource.scopeLogs)) {
      for (const record of list(scope?.logRecords)) {
        const api = named(record?.attributes, "event.name") === "api_request" ||
          record?.body?.stringValue === "claude_code.api_request";
        if (api) logRecords.push({ attributes: [{ key: "event.name", value: { stringValue: "api_request" } },
          ...keep(record.attributes, RECORD.filter(name => name !== "event.name"))] });
      }
    }
    if (logRecords.length) {
      resourceLogs.push({ resource: { attributes: keep(resource.resource.attributes, RESOURCE) },
        scopeLogs: [{ logRecords }] });
    }
  }
  return { resourceLogs };
}

// Claude can add arbitrary collector credentials at launch. Build a new HTTP request here.
const server = http.createServer(async (request, response) => {
  if (request.method !== "POST" || request.url !== local.pathname || request.headers.origin !== undefined) {
    response.writeHead(404).end();
    return;
  }
  const encoding = request.headers["content-encoding"];
  if (encoding && encoding !== "identity" && encoding !== "gzip") {
    response.writeHead(415).end();
    return;
  }
  let payload;
  try {
    const chunks = [];
    let length = 0;
    for await (const chunk of request) {
      length += chunk.length;
      if (length > 256 * 1024) {
        response.writeHead(413).end();
        return;
      }
      chunks.push(chunk);
    }
    let body = Buffer.concat(chunks);
    if (encoding === "gzip") body = zlib.gunzipSync(body, { maxOutputLength: 4 * 1024 * 1024 });
    payload = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(body));
  } catch {
    response.writeHead(400).end();
    return;
  }
  try {
    const result = await fetch(env.OTEL_EXPORTER_OTLP_LOGS_ENDPOINT, {
      method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify(accounting(payload)), redirect: "error",
      signal: AbortSignal.timeout(10000),
    });
    await result.body?.cancel();
    response.writeHead(result.status, { "content-type": "application/json" }).end(result.ok ? "{}" : "");
  } catch {
    response.writeHead(502).end();
  }
});
module.exports = server.listen(Number(local.port), "127.0.0.1");
