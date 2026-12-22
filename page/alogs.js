// Talking to aLogs from a plug-in's page (github.com/AniiLogs/aLogs, docs/plugin-makers.md).
//
// The page runs in a sandboxed frame: scripts run, but it can't reach aLogs, the player's files or the network beyond
// what HTML allows. It asks aLogs with postMessage; each answer carries back the `request` number it was sent with:
//   {type: "state"}                    -> {ok, state: {id, version, language, theme, running, status, settings}}
//   {type: "command", body: {command}} -> {ok}: a hosted\cmd-*.json file for the plug-in's program
//   {type: "save", changes: {...}}     -> {ok, settings}: merged into its settings.json
// `status` is the program's hosted\status.json (null while it isn't running or the file is older than 5 s).
"use strict";

const alogs = (() => {
  let next = 0;
  const waiting = new Map();
  window.addEventListener("message", (event) => {
    const data = event.data;
    if (!data || data.alogs !== 1) return;
    look(data.theme || data.state?.theme);
    const done = waiting.get(data.request);
    if (!done) return;
    waiting.delete(data.request);
    if (data.ok) done.resolve(data);
    else done.reject(new Error(data.error || "aLogs said no"));
  });
  // the theme the player chose for aLogs (older versions send none: style.css has the Night theme)
  function look(theme) {
    if (!theme?.colors) return;
    const root = document.documentElement.style;
    for (const [name, color] of Object.entries(theme.colors)) if (name.startsWith("--")) root.setProperty(name, color);
    root.colorScheme = theme.scheme === "light" ? "light" : "dark";
  }
  function ask(message) {
    const request = ++next;
    return new Promise((resolve, reject) => {
      waiting.set(request, { resolve, reject });
      parent.postMessage({ ...message, request }, "*");
      // opened outside aLogs (a browser, for a look at the layout): nobody answers
      setTimeout(() => {
        if (waiting.delete(request)) reject(new Error("no answer from aLogs"));
      }, 5000);
    });
  }
  return {
    state: () => ask({ type: "state" }).then((a) => a.state),
    command: (command, more = {}) => ask({ type: "command", body: { command, ...more } }),
    save: (changes) => ask({ type: "save", changes }).then((a) => a.settings),
  };
})();
