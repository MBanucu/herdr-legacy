import { afterEach, expect, test } from "bun:test";
import net, { createServer, type Server } from "node:net";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";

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

async function createProjectCwd(base: string, name: string) {
  const cwd = join(base, "projects", name);
  await mkdir(cwd, { recursive: true });
  return cwd;
}

async function writeChatLog(
  configDir: string,
  cwd: string,
  chatId: string,
  lines: unknown[],
) {
  const chatDir = join(configDir, "projects", basename(cwd), "chats", chatId);
  await mkdir(chatDir, { recursive: true });
  const content = lines.map((line) => JSON.stringify(line)).join("\n");
  await writeFile(join(chatDir, "log.jsonl"), `${content}\n`, "utf8");
  return chatDir;
}

function logLine(pid: number, timestamp: string, msg: string, data?: unknown) {
  return {
    level: "INFO",
    timestamp,
    pid,
    hostname: "test",
    msg,
    ...(data === undefined ? {} : { data }),
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

async function waitFor(predicate: () => boolean, timeoutMs = 1500) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (predicate()) return;
    await Bun.sleep(5);
  }
  throw new Error("timed out waiting for condition");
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

test("module is inert outside Herdr and only exports helpers", async () => {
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

  const reporter = module.startHerdrFreebuffReporter({
    env: { HERDR_ENV: "1", HERDR_PANE_ID: "test:p1" },
    configDir: "/tmp",
  });
  reporter.stop();
});

test("validates chat ids", async () => {
  const { isChatIdValid } = await importFresh();

  expect(isChatIdValid("2026-12-15T03-35-05.448Z")).toBe(true);
  expect(isChatIdValid("chat_a:b-1.2")).toBe(true);
  expect(isChatIdValid("a".repeat(512))).toBe(true);

  for (const invalid of [
    "",
    ".",
    "..",
    "a..b",
    "../escape",
    "a/b",
    "a\\b",
    "bad id",
    "bad\nid",
    "bad\0id",
    "a".repeat(513),
    "chat@id",
    undefined,
    123,
  ]) {
    expect(isChatIdValid(invalid as unknown as string)).toBe(false);
  }
});

test("config dir mirrors Freebuff absolute override rules", async () => {
  const { resolveConfigDir } = await importFresh();
  const base = await tempDirectory("config");
  const absolute = resolve(base, "custom-config");

  expect(
    resolveConfigDir({ FREEBUFF_CONFIG_DIR: absolute }, "/home/user"),
  ).toBe(absolute);
  expect(
    resolveConfigDir({ FREEBUFF_CONFIG_DIR: "relative-config" }, "/home/user"),
  ).toBeUndefined();
  expect(resolveConfigDir({ FREEBUFF_CONFIG_DIR: "" }, "/home/user")).toBe(
    join("/home/user", ".config", "manicode"),
  );
  expect(resolveConfigDir({}, "/home/user")).toBe(
    join("/home/user", ".config", "manicode"),
  );
  expect(resolveConfigDir({}, "")).toBeUndefined();
});

test("detects --continue start source and validated continue targets", async () => {
  const { continueTargetFromArgv, sessionStartSourceFromArgv } =
    await importFresh();
  const chatId = "2026-12-15T04-11-45.643Z";

  expect(sessionStartSourceFromArgv(["freebuff"])).toBe("startup");
  expect(sessionStartSourceFromArgv(["freebuff", "--continue", chatId])).toBe(
    "resume",
  );
  expect(sessionStartSourceFromArgv(["freebuff", `--continue=${chatId}`])).toBe(
    "resume",
  );
  expect(sessionStartSourceFromArgv(["freebuff", "--continue", "../bad"])).toBe(
    "resume",
  );

  expect(continueTargetFromArgv(["freebuff"])).toBeUndefined();
  expect(continueTargetFromArgv(["freebuff", "--continue", chatId])).toBe(chatId);
  expect(continueTargetFromArgv(["freebuff", `--continue=${chatId}`])).toBe(
    chatId,
  );
  expect(continueTargetFromArgv(["freebuff", "--continue"])).toBeUndefined();
  expect(continueTargetFromArgv(["freebuff", "--continue", "--last"])).toBeUndefined();
  expect(continueTargetFromArgv(["freebuff", "--continue=--last"])).toBeUndefined();
  expect(continueTargetFromArgv(["freebuff", "--continue", "../bad"])).toBeUndefined();
  expect(continueTargetFromArgv(["freebuff", "--continue", ""])).toBeUndefined();
  expect(
    continueTargetFromArgv([
      "freebuff",
      "--continue",
      "one-chat",
      `--continue=two-chat`,
    ]),
  ).toBeUndefined();
});

test("maps Windows socket paths to named pipes", async () => {
  const { socketEndpointFor } = await importFresh();
  expect(socketEndpointFor("herdr.sock", "win32")).toBe(
    "\\\\.\\pipe\\herdr.sock",
  );
  expect(socketEndpointFor("/tmp/herdr.sock", "linux")).toBe(
    "/tmp/herdr.sock",
  );
});

test("finds the active chat by this pid log tail and follows cwd changes", async () => {
  const { findActiveChat } = await importFresh();
  const base = await tempDirectory("scan");
  const configDir = join(base, "config");
  const cwdAlpha = await createProjectCwd(base, "alpha");
  const cwdBeta = await createProjectCwd(base, "beta");
  const pid = process.pid;

  await writeChatLog(configDir, cwdAlpha, "chat-a", [
    logLine(pid, "2026-12-15T04:11:45.000Z", "Main prompt finished"),
  ]);
  await writeChatLog(configDir, cwdAlpha, "chat-other-pid", [
    logLine(pid + 1000, "2026-12-15T04:11:46.000Z", "Main prompt finished"),
  ]);
  await writeChatLog(configDir, cwdAlpha, "chat-b", [
    logLine(pid, "2026-12-15T04:12:45.000Z", "Main prompt finished"),
  ]);
  await writeChatLog(configDir, cwdAlpha, "bad..chat", [
    logLine(pid, "2026-12-15T04:13:45.000Z", "Main prompt finished"),
  ]);
  await writeChatLog(configDir, cwdBeta, "chat-beta", [
    logLine(pid, "2026-12-15T04:10:45.000Z", "Beta prompt finished"),
  ]);

  expect(findActiveChat({ configDir, cwd: cwdAlpha, pid })).toBe("chat-b");
  expect(findActiveChat({ configDir, cwd: cwdBeta, pid })).toBe("chat-beta");

  // A malformed or unrelated-only log never produces a chat id.
  const cwdEmpty = await createProjectCwd(base, "empty");
  const emptyChatDir = join(
    configDir,
    "projects",
    "empty",
    "chats",
    "chat-empty",
  );
  await mkdir(emptyChatDir, { recursive: true });
  await writeFile(join(emptyChatDir, "log.jsonl"), "{not json\n", "utf8");
  expect(findActiveChat({ configDir, cwd: cwdEmpty, pid })).toBeUndefined();
});

test("follows --continue loaded-state hints and ignores startup preamble", async () => {
  const { findActiveChat } = await importFresh();
  const base = await tempDirectory("continue");
  const configDir = join(base, "config");
  const cwd = await createProjectCwd(base, "alpha");
  const pid = process.pid;
  const oldChat = "2026-12-15T04-11-45.643Z";
  const startupChat = "2026-12-15T04-11-57.217Z";
  const newChat = "2026-12-15T04-12-10.000Z";
  const argv = ["freebuff", "--continue", oldChat];

  await writeChatLog(configDir, cwd, oldChat, [
    logLine(100, "2026-12-15T04:11:51.000Z", "Old prompt finished"),
  ]);
  await writeChatLog(configDir, cwd, startupChat, [
    logLine(
      pid,
      "2026-12-15T04:11:57.300Z",
      "Auth token stays in the credentials file (keychain unavailable)",
    ),
    logLine(
      pid,
      "2026-12-15T04:11:58.300Z",
      "[chat-runtime] Freebuff session over; holding queued messages until rejoin",
    ),
  ]);

  expect(findActiveChat({ configDir, cwd, pid, argv })).toBeUndefined();

  await writeChatLog(configDir, cwd, startupChat, [
    logLine(
      pid,
      "2026-12-15T04:11:57.300Z",
      "Auth token stays in the credentials file (keychain unavailable)",
    ),
    logLine(
      pid,
      "2026-12-15T04:11:58.399Z",
      "Loaded chat state from chat directory",
      { chatId: oldChat },
    ),
  ]);
  expect(findActiveChat({ configDir, cwd, pid, argv })).toBe(oldChat);

  await writeChatLog(configDir, cwd, newChat, [
    logLine(
      pid,
      "2026-12-15T04:12:10.200Z",
      "[send-message] Sending message with sdk run config",
    ),
  ]);
  expect(findActiveChat({ configDir, cwd, pid, argv })).toBe(newChat);

  // Invalid loaded-state hints reject their candidate.
  const invalidStartupChat = "2026-12-15T04-13-57.217Z";
  await writeChatLog(configDir, cwd, invalidStartupChat, [
    logLine(pid, "2026-12-15T04:13:58.399Z", "Loaded chat state from chat directory", {
      chatId: "../escape",
    }),
  ]);
  expect(findActiveChat({ configDir, cwd, pid, argv: ["freebuff"] })).toBe(
    newChat,
  );
});

test("reports session identity, dedupes by chat, and reports later chats as new", async () => {
  const { startHerdrFreebuffReporter } = await importFresh();
  const { requests, socketPath } = await startRecordingServer("reporter");
  const base = await tempDirectory("report");
  const configDir = join(base, "config");
  const cwd = await createProjectCwd(base, "alpha");
  const pid = process.pid;
  const chatA = "2026-12-15T04-11-45.643Z";
  const chatB = "2026-12-15T04-12-10.000Z";

  await writeChatLog(configDir, cwd, chatA, [
    logLine(pid, "2026-12-15T04:11:46.000Z", "Main prompt finished"),
  ]);
  await writeChatLog(configDir, cwd, "chat-other-pid", [
    logLine(pid + 1000, "2026-12-15T04:11:47.000Z", "Main prompt finished"),
  ]);

  const reporter = startHerdrFreebuffReporter({
    env: {
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p1",
      HERDR_SOCKET_PATH: socketPath,
    },
    configDir,
    cwd,
    pid,
    argv: ["freebuff"],
    pollIntervalMs: 10,
  });
  cleanupTasks.push(() => reporter.stop());

  await waitFor(() => requests.length === 1);
  expect(requests).toHaveLength(1);
  const first = requests[0];
  expect(isRecord(first)).toBe(true);
  if (!isRecord(first) || !isRecord(first.params)) {
    throw new Error("missing report params");
  }
  expect(first.method).toBe("pane.report_agent_session");
  expect(first.params.pane_id).toBe("test:p1");
  expect(first.params.source).toBe("herdr:freebuff");
  expect(first.params.agent).toBe("freebuff");
  expect(first.params.agent_session_id).toBe(chatA);
  expect(first.params.session_start_source).toBe("startup");
  expect(typeof first.params.seq).toBe("number");
  expect("state" in first.params).toBe(false);

  // Repeated polls of the same chat do not produce another report.
  await Bun.sleep(50);
  expect(requests).toHaveLength(1);

  await writeChatLog(configDir, cwd, chatB, [
    logLine(pid, "2026-12-15T04:12:11.000Z", "Main prompt finished"),
  ]);
  await waitFor(() => requests.length === 2);
  const second = requests[1];
  if (!isRecord(second) || !isRecord(second.params)) {
    throw new Error("missing second report params");
  }
  expect(second.method).toBe("pane.report_agent_session");
  expect(second.params.agent_session_id).toBe(chatB);
  expect(second.params.session_start_source).toBe("new");
  expect(Number(second.params.seq)).toBeGreaterThan(Number(first.params.seq));
  expect("state" in second.params).toBe(false);

  reporter.stop();
  await writeChatLog(configDir, cwd, "2026-12-15T04-13-11.000Z", [
    logLine(pid, "2026-12-15T04:13:12.000Z", "Main prompt finished"),
  ]);
  await Bun.sleep(40);
  expect(requests).toHaveLength(2);
});

test("reports --continue chats with resume source after the loaded-state hint", async () => {
  const { startHerdrFreebuffReporter } = await importFresh();
  const { requests, socketPath } = await startRecordingServer("resume");
  const base = await tempDirectory("resume-report");
  const configDir = join(base, "config");
  const cwd = await createProjectCwd(base, "alpha");
  const pid = process.pid;
  const oldChat = "2026-12-15T04-11-45.643Z";
  const startupChat = "2026-12-15T04-11-57.217Z";
  const argv = ["freebuff", "--continue", oldChat];

  await writeChatLog(configDir, cwd, oldChat, [
    logLine(100, "2026-12-15T04:11:51.000Z", "Old prompt finished"),
  ]);
  await writeChatLog(configDir, cwd, startupChat, [
    logLine(
      pid,
      "2026-12-15T04:11:57.300Z",
      "Auth token stays in the credentials file (keychain unavailable)",
    ),
  ]);

  const reporter = startHerdrFreebuffReporter({
    env: {
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p2",
      HERDR_SOCKET_PATH: socketPath,
    },
    configDir,
    cwd,
    pid,
    argv,
    pollIntervalMs: 10,
  });
  cleanupTasks.push(() => reporter.stop());

  await Bun.sleep(50);
  expect(requests).toHaveLength(0);

  await writeChatLog(configDir, cwd, startupChat, [
    logLine(
      pid,
      "2026-12-15T04:11:58.399Z",
      "Loaded chat state from chat directory",
      { chatId: oldChat },
    ),
  ]);
  await waitFor(() => requests.length === 1);
  const report = requests[0];
  if (!isRecord(report) || !isRecord(report.params)) {
    throw new Error("missing resume report params");
  }
  expect(report.method).toBe("pane.report_agent_session");
  expect(report.params.agent_session_id).toBe(oldChat);
  expect(report.params.session_start_source).toBe("resume");
});

test("reporter follows cwd changes between projects", async () => {
  const { startHerdrFreebuffReporter } = await importFresh();
  const { requests, socketPath } = await startRecordingServer("cwd-change");
  const base = await tempDirectory("cwd-change-report");
  const configDir = join(base, "config");
  const cwdAlpha = await createProjectCwd(base, "alpha");
  const cwdBeta = await createProjectCwd(base, "beta");
  const pid = process.pid;
  const chatAlpha = "2026-12-15T04-20-00.000Z";
  const chatBeta = "2026-12-15T04-21-00.000Z";

  await writeChatLog(configDir, cwdAlpha, chatAlpha, [
    logLine(pid, "2026-12-15T04:20:01.000Z", "Alpha prompt finished"),
  ]);
  await writeChatLog(configDir, cwdBeta, chatBeta, [
    logLine(pid, "2026-12-15T04:21:01.000Z", "Beta prompt finished"),
  ]);

  let currentCwd = cwdAlpha;
  const reporter = startHerdrFreebuffReporter({
    env: {
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p4",
      HERDR_SOCKET_PATH: socketPath,
    },
    configDir,
    cwd: () => currentCwd,
    pid,
    argv: ["freebuff"],
    pollIntervalMs: 10,
  });
  cleanupTasks.push(() => reporter.stop());

  await waitFor(() => requests.length === 1);
  const first = requests[0];
  if (!isRecord(first) || !isRecord(first.params)) {
    throw new Error("missing first report params");
  }
  expect(first.params.agent_session_id).toBe(chatAlpha);
  expect(first.params.session_start_source).toBe("startup");

  currentCwd = cwdBeta;
  await waitFor(() => requests.length === 2);
  const second = requests[1];
  if (!isRecord(second) || !isRecord(second.params)) {
    throw new Error("missing second report params");
  }
  expect(second.params.agent_session_id).toBe(chatBeta);
  expect(second.params.session_start_source).toBe("new");
  expect(Number(second.params.seq)).toBeGreaterThan(Number(first.params.seq));
});

test("keeps the initial source on delivery retry and uses new for later chats", async () => {
  const { startHerdrFreebuffReporter } = await importFresh();
  const base = await tempDirectory("retry");
  const socketPath = join(base, "herdr.sock");
  const configDir = join(base, "config");
  const cwd = await createProjectCwd(base, "alpha");
  const pid = process.pid;
  const chatA = "2026-12-15T06-00-00.000Z";
  const chatB = "2026-12-15T06-01-00.000Z";
  const requests: unknown[] = [];
  let connections = 0;
  const server: Server = createServer((socket) => {
    connections += 1;
    if (connections === 1) {
      socket.destroy();
      return;
    }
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

  await writeChatLog(configDir, cwd, chatA, [
    logLine(pid, "2026-12-15T06:00:01.000Z", "Alpha prompt finished"),
  ]);
  const reporter = startHerdrFreebuffReporter({
    env: {
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p5",
      HERDR_SOCKET_PATH: socketPath,
    },
    configDir,
    cwd,
    pid,
    argv: ["freebuff", "--continue", chatA],
    pollIntervalMs: 10,
  });
  cleanupTasks.push(() => reporter.stop());

  await waitFor(() => requests.length === 1);
  const first = requests[0];
  if (!isRecord(first) || !isRecord(first.params)) {
    throw new Error("missing retried report params");
  }
  expect(first.params.agent_session_id).toBe(chatA);
  expect(first.params.session_start_source).toBe("resume");

  await writeChatLog(configDir, cwd, chatB, [
    logLine(pid, "2026-12-15T06:01:01.000Z", "Beta prompt finished"),
  ]);
  await waitFor(() => requests.length === 2);
  const second = requests[1];
  if (!isRecord(second) || !isRecord(second.params)) {
    throw new Error("missing later report params");
  }
  expect(second.params.agent_session_id).toBe(chatB);
  expect(second.params.session_start_source).toBe("new");
  expect(Number(second.params.seq)).toBeGreaterThan(Number(first.params.seq));
});

test("fails quietly when the socket or log data is bad", async () => {
  const { findActiveChat, startHerdrFreebuffReporter } = await importFresh();
  const base = await tempDirectory("quiet");
  const configDir = join(base, "config");
  const cwd = await createProjectCwd(base, "alpha");
  const pid = process.pid;

  await writeChatLog(configDir, cwd, "bad..chat", [
    logLine(pid, "2026-12-15T04:11:46.000Z", "Main prompt finished"),
  ]);
  await writeChatLog(configDir, cwd, "chat-a", [
    logLine(pid, "2026-12-15T04:11:46.000Z", "Main prompt finished"),
  ]);

  expect(findActiveChat({ configDir, cwd, pid })).toBe("chat-a");
  expect(
    findActiveChat({ configDir: join(base, "missing"), cwd, pid }),
  ).toBeUndefined();
  expect(findActiveChat({ configDir, cwd: join(base, "missing"), pid })).toBeUndefined();
  expect(
    findActiveChat({
      configDir: "relative-config",
      cwd,
      pid,
    }),
  ).toBeUndefined();

  const reporter = startHerdrFreebuffReporter({
    env: {
      HERDR_ENV: "1",
      HERDR_PANE_ID: "test:p3",
      HERDR_SOCKET_PATH: join(base, "missing.sock"),
    },
    configDir,
    cwd,
    pid,
    argv: ["freebuff"],
    pollIntervalMs: 10,
  });
  await Bun.sleep(40);
  reporter.stop();
});
