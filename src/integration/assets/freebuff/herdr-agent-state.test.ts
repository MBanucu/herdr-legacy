import { afterEach, expect, test } from "bun:test";
import net, { createServer, type Server } from "node:net";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Never let a developer's live Herdr environment start the reporter during tests.
for (const name of [
  "HERDR_ENV",
  "HERDR_PANE_ID",
  "HERDR_SOCKET_PATH",
  "HERDR_TAB_ID",
  "HERDR_WORKSPACE_ID",
]) {
  delete process.env[name];
}

const modulePath = "./herdr-agent-state.ts";
let importCounter = 0;
const temporaryDirectories: string[] = [];
const cleanupTasks: Array<() => Promise<void> | void> = [];

afterEach(async () => {
  while (cleanupTasks.length > 0) {
    await cleanupTasks.pop()?.();
  }
  await Promise.all(
    temporaryDirectories.map((directory) =>
      rm(directory, { recursive: true, force: true }),
    ),
  );
  temporaryDirectories.length = 0;
});

async function importFresh() {
  importCounter += 1;
  return import(`${modulePath}?test=${importCounter}`);
}

async function tempDirectory(name: string) {
  const directory = await mkdtemp(join(tmpdir(), `herdr-freebuff-${name}-`));
  temporaryDirectories.push(directory);
  return directory;
}

async function startRecordingServer(name: string) {
  const base = await tempDirectory(name);
  const socketPath = join(base, "herdr.sock");
  const requests: unknown[] = [];
  const server: Server = createServer((socket) => {
    let input = "";
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => {
      input += chunk;
      const newline = input.indexOf("\n");
      if (newline === -1) return;
      requests.push(JSON.parse(input.slice(0, newline)));
      socket.end("{}\n");
    });
  });
  await new Promise<void>((resolvePromise, reject) => {
    server.once("error", reject);
    const endpoint =
      process.platform === "win32" ? `\\\\.\\pipe\\${socketPath}` : socketPath;
    server.listen(endpoint, resolvePromise);
  });
  cleanupTasks.push(async () => {
    await new Promise<void>((resolvePromise) => server.close(() => resolvePromise()));
  });
  return { requests, socketPath };
}

test("module is inert outside Herdr and keeps only deprecated compatibility exports", async () => {
  const originalCreateConnection = net.createConnection;
  let connectionAttempted = false;
  net.createConnection = ((...args: unknown[]) => {
    connectionAttempted = true;
    return Reflect.apply(originalCreateConnection, net, args);
  }) as typeof net.createConnection;
  let module;
  try {
    module = await importFresh();
  } finally {
    net.createConnection = originalCreateConnection;
  }

  // A Freebuff local agent module without id/model is skipped by Freebuff's loader.
  expect("default" in module).toBe(false);
  expect(module.id).toBeUndefined();
  expect(module.model).toBeUndefined();
  expect(connectionAttempted).toBe(false);
  expect(module.SOURCE).toBe("herdr:freebuff");
  expect(module.AGENT).toBe("freebuff");
  expect(module.isReporterEnabled({})).toBe(false);
  expect(
    module.isReporterEnabled({
      HERDR_ENV: "0",
      HERDR_PANE_ID: "test:p1",
      HERDR_SOCKET_PATH: "socket",
    }),
  ).toBe(false);
  expect(
    module.isReporterEnabled({
      HERDR_ENV: "1",
      HERDR_PANE_ID: "",
      HERDR_SOCKET_PATH: "socket",
    }),
  ).toBe(false);
  expect(
    module.isReporterEnabled({
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p1",
      HERDR_SOCKET_PATH: "",
    }),
  ).toBe(false);
  expect(
    module.isReporterEnabled({
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p1",
      HERDR_SOCKET_PATH: "socket",
    }),
  ).toBe(true);

  const reporter = module.startHerdrFreebuffReporter({
    env: { HERDR_ENV: "1", HERDR_PANE_ID: "test:p1" },
  });
  expect(typeof reporter.stop).toBe("function");
  reporter.stop();
  reporter.stop();
});

test("compatibility reporter performs no discovery or reporting even inside Herdr", async () => {
  const { startHerdrFreebuffReporter } = await importFresh();
  const { requests, socketPath } = await startRecordingServer("quiet");
  const base = await tempDirectory("config");
  const configDir = join(base, "config");
  const cwd = join(base, "projects", "alpha");
  const chatDir = join(configDir, "projects", "alpha", "chats", "old-chat");
  await mkdir(cwd, { recursive: true });
  await mkdir(chatDir, { recursive: true });
  await writeFile(
    join(chatDir, "log.jsonl"),
    `${JSON.stringify({
      level: "INFO",
      timestamp: "2026-12-15T04:11:46.000Z",
      pid: process.pid,
      hostname: "test",
      msg: "Main prompt finished",
    })}\n`,
    "utf8",
  );

  const reporter = startHerdrFreebuffReporter({
    env: {
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p1",
      HERDR_SOCKET_PATH: socketPath,
    },
    configDir,
    cwd,
    pid: process.pid,
    argv: ["freebuff", "--continue", "old-chat"],
    pollIntervalMs: 10,
  });
  cleanupTasks.push(() => reporter.stop());

  await Bun.sleep(50);
  expect(requests).toHaveLength(0);
  reporter.stop();
  await Bun.sleep(20);
  expect(requests).toHaveLength(0);
});
