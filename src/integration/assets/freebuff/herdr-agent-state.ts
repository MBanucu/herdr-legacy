// installed by herdr
// managed by herdr; reinstalling or updating the integration overwrites this file.
// add custom modules beside this file instead of editing it.
// HERDR_INTEGRATION_ID=freebuff
// HERDR_INTEGRATION_VERSION=1
// @ts-nocheck

import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

export const POLL_INTERVAL_MS = 500;

const SOURCE = "herdr:freebuff";
const AGENT = "freebuff";
const LOG_FILE_NAME = "log.jsonl";
const LOADED_CHAT_STATE_MSG = "Loaded chat state from chat directory";
const MAX_CHAT_ID_BYTES = 512;
const MAX_LOG_LINE_BYTES = 64 * 1024;
const LOG_TAIL_BYTES = 64 * 1024;
const CHAT_ID_PATTERN = /^[A-Za-z0-9._:-]+$/;
const STARTUP_PREAMBLE_MESSAGES = new Set([
  "Auth token stays in the credentials file (keychain unavailable)",
  "Enhanced CLI fingerprint generated successfully",
  "Removed stale renderer library copies from the temp directory",
  "[chat-runtime] Freebuff session over; holding queued messages until rejoin",
  "Loaded chat state from chat directory",
  "No readable state files in chat directory",
]);

export function isReporterEnabled(env = process.env) {
  return (
    env?.HERDR_ENV === "1" &&
    typeof env?.HERDR_SOCKET_PATH === "string" &&
    env.HERDR_SOCKET_PATH.length > 0 &&
    typeof env?.HERDR_PANE_ID === "string" &&
    env.HERDR_PANE_ID.length > 0
  );
}

export function resolveConfigDir(env = process.env, homedir = os.homedir()) {
  const override = env?.FREEBUFF_CONFIG_DIR;
  if (typeof override === "string" && override.length > 0) {
    return path.isAbsolute(override) ? override : undefined;
  }
  if (typeof homedir !== "string" || homedir.length === 0) {
    return undefined;
  }
  return path.join(homedir, ".config", "manicode");
}

export function isChatIdValid(chatId) {
  if (typeof chatId !== "string") return false;
  if (
    chatId.length === 0 ||
    chatId === "." ||
    chatId === ".." ||
    chatId.includes("..")
  ) {
    return false;
  }
  if (!CHAT_ID_PATTERN.test(chatId)) return false;
  return Buffer.byteLength(chatId, "utf8") <= MAX_CHAT_ID_BYTES;
}

export function sessionStartSourceFromArgv(argv = process.argv) {
  const args = Array.isArray(argv) ? argv : [];
  return args.some(
    (arg) =>
      typeof arg === "string" &&
      (arg === "--continue" || arg.startsWith("--continue=")),
  )
    ? "resume"
    : "startup";
}

export function continueTargetFromArgv(argv = process.argv) {
  if (!Array.isArray(argv)) return undefined;
  const targets = new Set();
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (typeof arg !== "string") continue;
    let value;
    if (arg === "--continue") {
      const next = argv[index + 1];
      if (typeof next !== "string" || next.startsWith("-")) {
        return undefined;
      }
      value = next;
    } else if (arg.startsWith("--continue=")) {
      value = arg.slice("--continue=".length);
    } else {
      continue;
    }
    if (!isChatIdValid(value) || value.startsWith("-")) return undefined;
    targets.add(value);
  }
  if (targets.size !== 1) return undefined;
  for (const target of targets) return target;
  return undefined;
}

export function socketEndpointFor(socketPath, platform = process.platform) {
  return platform === "win32" ? `\\\\.\\pipe\\${socketPath}` : socketPath;
}

function safeLstat(filePath) {
  try {
    return fs.lstatSync(filePath);
  } catch {
    return undefined;
  }
}

function safeRealpath(filePath) {
  try {
    return fs.realpathSync(filePath);
  } catch {
    return undefined;
  }
}

function resolveChatDirectory(chatsDir, canonicalChats, chatId) {
  if (!isChatIdValid(chatId)) return undefined;
  const chatDir = path.join(chatsDir, chatId);
  const metadata = safeLstat(chatDir);
  if (!metadata || metadata.isSymbolicLink() || !metadata.isDirectory()) {
    return undefined;
  }
  const canonicalChatDir = safeRealpath(chatDir);
  if (!canonicalChatDir || canonicalChatDir !== path.join(canonicalChats, chatId)) {
    return undefined;
  }
  return { chatDir, canonicalChatDir };
}

function readTailLines(logPath) {
  let fd;
  try {
    fd = fs.openSync(logPath, "r");
    const stat = fs.fstatSync(fd);
    if (!stat.isFile() || stat.size <= 0) return [];
    const start = Math.max(0, stat.size - LOG_TAIL_BYTES);
    const length = stat.size - start;
    const buffer = Buffer.allocUnsafe(length);
    let read = 0;
    while (read < length) {
      const count = fs.readSync(fd, buffer, read, length - read, start + read);
      if (count <= 0) break;
      read += count;
    }
    const text = buffer.toString("utf8", 0, read);
    const lines = text.split("\n");
    if (start > 0) lines.shift();
    return lines.filter(
      (line) => line.length > 0 && Buffer.byteLength(line, "utf8") <= MAX_LOG_LINE_BYTES,
    );
  } catch {
    return [];
  } finally {
    if (fd !== undefined) {
      try {
        fs.closeSync(fd);
      } catch {}
    }
  }
}

function scanChatLog(chatsDir, canonicalChats, directoryChatId, pid, continueTarget) {
  const directory = resolveChatDirectory(chatsDir, canonicalChats, directoryChatId);
  if (!directory) return undefined;
  const logPath = path.join(directory.chatDir, LOG_FILE_NAME);
  const logMetadata = safeLstat(logPath);
  if (!logMetadata || logMetadata.isSymbolicLink() || !logMetadata.isFile()) {
    return undefined;
  }
  const canonicalLog = safeRealpath(logPath);
  if (canonicalLog !== path.join(directory.canonicalChatDir, LOG_FILE_NAME)) {
    return undefined;
  }

  const lines = readTailLines(logPath);
  let hasPidLine = false;
  let latestTimestamp = "";
  let latestLine = -1;
  let loadedHintSeen = false;
  let loadedHint;
  let hintTimestamp = "";
  let hasActivity = false;

  for (let index = 0; index < lines.length; index += 1) {
    let record;
    try {
      record = JSON.parse(lines[index]);
    } catch {
      continue;
    }
    if (!record || typeof record !== "object" || Array.isArray(record)) continue;
    if (record.pid !== pid) continue;

    hasPidLine = true;
    const timestamp = typeof record.timestamp === "string" ? record.timestamp : "";
    if (
      latestLine < 0 ||
      timestamp > latestTimestamp ||
      (timestamp === latestTimestamp && index > latestLine)
    ) {
      latestTimestamp = timestamp;
      latestLine = index;
    }
    const message = typeof record.msg === "string" ? record.msg : undefined;
    if (!message || !STARTUP_PREAMBLE_MESSAGES.has(message)) {
      hasActivity = true;
    }
    if (message === LOADED_CHAT_STATE_MSG) {
      loadedHintSeen = true;
      hintTimestamp = timestamp;
      const hint =
        record.data &&
        typeof record.data === "object" &&
        !Array.isArray(record.data) &&
        typeof record.data.chatId === "string"
          ? record.data.chatId
          : undefined;
      loadedHint = hint && isChatIdValid(hint) ? hint : undefined;
    }
  }

  if (!hasPidLine && !loadedHintSeen) return undefined;
  if (loadedHintSeen) {
    if (!loadedHint) return undefined;
    if (!resolveChatDirectory(chatsDir, canonicalChats, loadedHint)) {
      return undefined;
    }
    return {
      chatId: loadedHint,
      timestamp: latestTimestamp > hintTimestamp ? latestTimestamp : hintTimestamp,
      mtime: logMetadata.mtimeMs,
    };
  }
  if (!hasPidLine) return undefined;
  if (
    continueTarget &&
    continueTarget !== directoryChatId &&
    !hasActivity
  ) {
    return undefined;
  }
  return {
    chatId: directoryChatId,
    timestamp: latestTimestamp,
    mtime: logMetadata.mtimeMs,
  };
}

export function findActiveChat({ configDir, cwd, pid = process.pid, argv = process.argv }) {
  try {
    if (typeof configDir !== "string" || !path.isAbsolute(configDir)) {
      return undefined;
    }
    if (typeof cwd !== "string" || !path.isAbsolute(cwd)) {
      return undefined;
    }
    const canonicalConfig = safeRealpath(configDir);
    const canonicalCwd = safeRealpath(cwd);
    if (!canonicalConfig || !canonicalCwd) return undefined;
    try {
      if (!fs.statSync(canonicalConfig).isDirectory()) return undefined;
      if (!fs.statSync(canonicalCwd).isDirectory()) return undefined;
    } catch {
      return undefined;
    }
    const slug = path.basename(canonicalCwd);
    if (
      !slug ||
      slug === "." ||
      slug === ".." ||
      slug.includes("/") ||
      slug.includes("\\") ||
      slug.includes("\0")
    ) {
      return undefined;
    }

    const projectsDir = path.join(configDir, "projects");
    const canonicalProjects = safeRealpath(projectsDir);
    if (
      !canonicalProjects ||
      canonicalProjects !== path.join(canonicalConfig, "projects")
    ) {
      return undefined;
    }
    const projectDir = path.join(projectsDir, slug);
    const canonicalProject = safeRealpath(projectDir);
    if (
      !canonicalProject ||
      canonicalProject !== path.join(canonicalProjects, slug)
    ) {
      return undefined;
    }
    const chatsDir = path.join(projectDir, "chats");
    const canonicalChats = safeRealpath(chatsDir);
    if (
      !canonicalChats ||
      canonicalChats !== path.join(canonicalProject, "chats")
    ) {
      return undefined;
    }
    try {
      if (!fs.statSync(canonicalChats).isDirectory()) return undefined;
    } catch {
      return undefined;
    }

    const continueTarget = continueTargetFromArgv(argv);
    const entries = fs.readdirSync(chatsDir, { withFileTypes: true });
    let best;
    for (const entry of entries) {
      if (!entry.isDirectory() || entry.isSymbolicLink()) continue;
      const chatId = entry.name;
      if (!isChatIdValid(chatId)) continue;
      const candidate = scanChatLog(
        chatsDir,
        canonicalChats,
        chatId,
        pid,
        continueTarget,
      );
      if (!candidate) continue;
      if (
        !best ||
        candidate.timestamp > best.timestamp ||
        (candidate.timestamp === best.timestamp &&
          (candidate.mtime > best.mtime ||
            (candidate.mtime === best.mtime && candidate.chatId > best.chatId)))
      ) {
        best = candidate;
      }
    }
    return best?.chatId;
  } catch {
    return undefined;
  }
}

function sendRequestAttempt(request, socketPath, timeoutMs) {
  return new Promise((resolve) => {
    let done = false;
    let timer;
    let socket;
    const finish = (delivered) => {
      if (done) return;
      done = true;
      if (timer !== undefined) {
        try {
          clearTimeout(timer);
        } catch {}
      }
      try {
        socket?.destroy();
      } catch {}
      resolve(delivered);
    };
    try {
      socket = net.createConnection(socketEndpointFor(socketPath, process.platform));
      socket.on("error", () => finish(false));
      socket.on("connect", () => {
        try {
          socket.write(`${JSON.stringify(request)}\n`);
        } catch {
          finish(false);
        }
      });
      socket.on("data", () => finish(true));
      socket.on("end", () => finish(false));
      socket.on("close", () => finish(false));
      socket.unref?.();
      timer = setTimeout(() => finish(false), timeoutMs);
      timer.unref?.();
    } catch {
      finish(false);
    }
  });
}

async function sendRequest(request, socketPath) {
  try {
    return await sendRequestAttempt(request, socketPath, 500);
  } catch {
    return false;
  }
}

export function startHerdrFreebuffReporter(options = {}) {
  const env = options.env ?? process.env;
  if (!isReporterEnabled(env)) {
    return { stop() {} };
  }
  const socketPath = env.HERDR_SOCKET_PATH;
  const paneId = env.HERDR_PANE_ID;
  let homedir = options.homedir;
  if (homedir === undefined) {
    try {
      homedir = os.homedir();
    } catch {
      homedir = undefined;
    }
  }
  const configDir = options.configDir ?? resolveConfigDir(env, homedir);
  if (
    typeof configDir !== "string" ||
    !path.isAbsolute(configDir)
  ) {
    return { stop() {} };
  }
  const pid = options.pid ?? process.pid;
  const argv = options.argv ?? process.argv;
  const cwdOption = options.cwd;
  const currentCwd = () =>
    typeof cwdOption === "function"
      ? cwdOption()
      : typeof cwdOption === "string"
        ? cwdOption
        : process.cwd();
  const initialStartSource = sessionStartSourceFromArgv(argv);
  const pollIntervalMs =
    Number.isFinite(options.pollIntervalMs) && options.pollIntervalMs > 0
      ? options.pollIntervalMs
      : POLL_INTERVAL_MS;

  let stopped = false;
  let timer;
  let polling = false;
  let lastChatId;
  let initialChatId;
  let reportSeq = Date.now() * 1000;
  const nextReportSeq = () => {
    reportSeq += 1;
    return reportSeq;
  };

  const poll = () => {
    if (stopped || polling) return;
    polling = true;
    try {
      let cwd;
      try {
        cwd = currentCwd();
      } catch {
        return;
      }
      const chatId = findActiveChat({ configDir, cwd, pid, argv });
      if (!chatId || chatId === lastChatId) return;
      if (initialChatId === undefined) {
        initialChatId = chatId;
      }
      const sessionStartSource =
        chatId === initialChatId ? initialStartSource : "new";
      lastChatId = chatId;
      const request = {
        id: `${SOURCE}:session:${Date.now()}:${Math.random().toString(36).slice(2)}`,
        method: "pane.report_agent_session",
        params: {
          pane_id: paneId,
          source: SOURCE,
          agent: AGENT,
          seq: nextReportSeq(),
          agent_session_id: chatId,
          session_start_source: sessionStartSource,
        },
      };
      void sendRequest(request, socketPath).then((delivered) => {
        if (!delivered && !stopped && lastChatId === chatId) {
          lastChatId = undefined;
        }
      });
    } catch {
    } finally {
      polling = false;
    }
  };

  try {
    poll();
    timer = setInterval(poll, pollIntervalMs);
    timer.unref?.();
  } catch {}
  return {
    stop() {
      stopped = true;
      if (timer !== undefined) {
        try {
          clearInterval(timer);
        } catch {}
        timer = undefined;
      }
    },
  };
}

try {
  if (isReporterEnabled(process.env)) {
    startHerdrFreebuffReporter();
  }
} catch {}
