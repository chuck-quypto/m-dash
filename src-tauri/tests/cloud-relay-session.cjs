// Synthetic Claude exporter. The launch environment and the setup process are independent.
const assert = require("node:assert/strict");
const path = require("node:path");
const { once } = require("node:events");

const attr = (key, value) => ({ key, value: { stringValue: value } });
// One accounting record carrying fields that must not leave the VM, and one prompt event.
const payload = { resourceLogs: [{
  resource: { attributes: [attr("service.name", "claude-code"), attr("host.name", "private-host")] },
  scopeLogs: [{ logRecords: [
    { attributes: [attr("event.name", "api_request"), attr("request_id", "req1"),
      attr("user.account_uuid", "a"), attr("organization.id", "o"), attr("user.email", "person@example.com"),
      attr("input_tokens", "10"), attr("prompt", "private prompt")] },
    { attributes: [attr("event.name", "user_prompt"), attr("prompt", "private prompt")] },
  ] }],
}] };

async function main() {
  const directory = path.join(process.env.HOME, ".claude");
  const settings = require(path.join(directory, "settings.json"));
  const env = { ...settings.env, ...process.env };
  const endpoint = new URL(env.OTEL_EXPORTER_OTLP_LOGS_ENDPOINT);
  assert.equal(endpoint.hostname, "127.0.0.1");
  const headers = { "content-type": "application/json" };
  for (const key of ["OTEL_EXPORTER_OTLP_HEADERS", "OTEL_EXPORTER_OTLP_LOGS_HEADERS"]) {
    if (env[key]) {
      const [name, value] = env[key].split("=");
      headers[name] = value;
    }
  }
  let listener;
  try {
    for (const group of settings.hooks?.SessionStart ?? []) {
      for (const hook of group.hooks) {
        const file = hook.command.match(/^node "\$HOME\/\.claude\/([\w.-]+)"/)[1];
        listener = require(path.join(directory, file));
        await once(listener, "listening");
      }
    }
    const response = await fetch(endpoint, {
      method: "POST", headers, body: JSON.stringify(payload), redirect: "error",
      signal: AbortSignal.timeout(5000),
    });
    assert.equal(response.status, 200);
    await response.text();
  } finally {
    listener?.close();
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
