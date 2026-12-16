// installed by herdr
// managed by herdr; reinstalling or updating the integration overwrites this file.
// add custom modules beside this file instead of editing it.
// HERDR_INTEGRATION_ID=freebuff
// HERDR_INTEGRATION_VERSION=2
// @ts-nocheck

// Deprecated compatibility module.
//
// Herdr owns native Freebuff session discovery on the server: it resolves the
// active chat from the foreground process and Freebuff project logs, then
// restores with `freebuff --continue <id>`. Earlier versions of this module
// duplicated that discovery by scanning logs and reporting over the socket.
// This module performs no discovery or reporting. Current Herdr servers still
// accept legacy `herdr:freebuff` / `freebuff` reports as optional hints.
//
// Reinstall the integration to replace an older reporter file with this no-op,
// then restart Freebuff if you want to unload an already-loaded reporter.
// Uninstalling removes only this managed file. Native discovery and restore
// work without reinstalling or restarting Freebuff.

export const SOURCE = "herdr:freebuff";
export const AGENT = "freebuff";

export function isReporterEnabled(env = process.env) {
  return (
    env?.HERDR_ENV === "1" &&
    typeof env?.HERDR_SOCKET_PATH === "string" &&
    env.HERDR_SOCKET_PATH.length > 0 &&
    typeof env?.HERDR_PANE_ID === "string" &&
    env.HERDR_PANE_ID.length > 0
  );
}

export function startHerdrFreebuffReporter() {
  return { stop() {} };
}

try {
  if (isReporterEnabled(process.env)) {
    startHerdrFreebuffReporter();
  }
} catch {}
