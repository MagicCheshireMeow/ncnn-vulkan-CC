

(function () {
  "use strict";


  var SIGNATURES = {
    getUpdateState: [],
    pollUpdateEvents: [],
    checkNow: [],


    resolvePrompt: ["promptId", "action", "payload"],

    uiLog: ["message"],
    getGithubMirror: [],
    setGithubMirror: ["enabled", "url", "mode"],
    setSource: ["source"],
    setWorkflows: ["workflows", "videoRef", "full"],
    setVerifySha256: ["enabled"],
    setMaxConcurrent: ["value"],
    getDownloadConcurrency: [],
    setDownloadConcurrency: ["value"],
    setKeepOldVersions: ["policy"],
    chooseLocation: ["kind"],
    confirmLocation: ["kind", "path", "force"],
    enqueueDownload: ["kind", "version"],
    checkNowEngine: ["engine"],
    setSourceEngine: ["source", "engine"],
    enqueueDownloadEngine: ["engine", "kind", "version", "groups"],
    getEngineState: ["engine"],
    setSelectedGroups: ["engine", "groups"],

    pauseDownload: ["taskId"],
    cancelDownload: ["taskId"],
    deleteDownloadTask: ["taskId"],
    retryDownload: ["taskId"],
    clearFinishedDownloads: [],
    clearSnooze: ["kind"],
    clearIgnore: ["kind"],
    setManualVersion: ["version"],
    openDownloadPage: ["kind"],

    bind_window: ["window"],
    getAppInfo: [],
    getWindowTransparency: [],
    getWindowBackdrop: [],
    setWindowTransparency: ["mode"],
    setWindowBackdrop: ["mode"],
    applyStartupTransparency: [],
    winMinimize: [],
    winMaximize: [],
    winRestore: [],
    winToggleMaximize: [],
    winState: [],
    onWindowState: ["state", "maximized"],
    requestClose: [],
    hideToTray: [],
    forceClose: [],
    confirmForceClose: ["token"],
    confirmCloseCancel: ["token"],
    browseConfig: [],
    listDir: ["path", "filterKey"],
    normalizePath: ["raw"],
    rememberDir: ["path"],
    buildCommand: ["cfg"],
    runCommand: ["cfg"],
    stopProcess: [],
    pollLogs: [],
    showHelp: ["engine"],
    pickFiles: ["filterKey", "multiple"],
    pickFolder: [],
    pickSaveFile: ["defaultName"],
    getCliInfo: ["engine"],
    listVulkanDevices: ["engine"],
    listNativeVulkanDevices: [],
    pickCli: ["path"],
    saveConfig: ["cfg"],
    loadConfig: [],

    queueEnqueue: ["cfg"],
    queueList: [],
    queuePause: ["taskId"],
    queueResume: ["taskId"],
    queueStopTask: ["taskId"],
    queueDelete: ["taskId"],
    queueMove: ["taskId", "delta"],
    queueReorder: ["taskId", "toIndex"],
    queueNext: [],
    queueFinish: ["taskId", "code", "reason"],
    queueClearFinished: [],

    openOutput: ["path", "reveal"],
    hwSnapshot: ["device"],

    scanLoras: ["modelsDir"],
    readImageDataUrl: ["path"],
    skillList: [],
    skillCreate: ["payload"],
    skillDelete: ["id"],
    skillExport: ["id", "dest"],
    skillImportZip: ["path"],
    skillImportFolder: ["path"],
    skillImportFile: ["path"],
    skillInstallUrl: ["url"],

    appUpdateStatus: [],
    appUpdateCheck: [],
    appUpdateDownload: [],
    appUpdateApply: []
  };


  var SNAKE_FALLBACK = { getAppInfo: "get_app_info" };


  function getInvoke() {
    var core = window.__TAURI__;
    if (core && core.core && typeof core.core.invoke === "function") return core.core.invoke;
    var internals = window.__TAURI_INTERNALS__;
    if (internals && typeof internals.invoke === "function") return internals.invoke;
    return null;
  }


  var eventBuffer = [];
  var listening = false;
  var listenUnlisten = null;


  function bridgeLog(line) {
    try { console.log("[h3] event:" + line); } catch (ignored) {  }
    try { call("uiLog", ["event:" + line]); } catch (ignored2) {  }
  }


  function getEventApi() {
    var core = window.__TAURI__;
    var internals = window.__TAURI_INTERNALS__;
    var candidates = [
      ["window.__TAURI__.event", core && core.event],
      ["window.__TAURI__.core.event", core && core.core && core.core.event],
      ["window.__TAURI_INTERNALS__.event", internals && internals.event],
      ["window.__TAURI_PLUGIN_EVENT__", window.__TAURI_PLUGIN_EVENT__]
    ];
    for (var i = 0; i < candidates.length; i++) {
      if (candidates[i][1] && typeof candidates[i][1].listen === "function") {
        return { api: candidates[i][1], name: candidates[i][0] };
      }
    }
    return null;
  }

  var apiShapeLogged = false;
  var recvKindsLogged = {};
  var lastProgressRecvLog = 0;

  function logApiShape(resolved) {
    if (apiShapeLogged) return;
    apiShapeLogged = true;
    var core = window.__TAURI__;
    var internals = window.__TAURI_INTERNALS__;
    bridgeLog("api-shape tauri=" + (core ? "object" : "undefined")
      + " event.listen=" + (core && core.event && typeof core.event.listen === "function")
      + " internals.listen=" + (internals && typeof internals.listen === "function")
      + " resolved=" + (resolved ? resolved.name : "none"));
  }

  function startEventBridge() {
    if (listening || listenUnlisten || eventBuffer.__subscribed) return;
    var found = getEventApi();
    logApiShape(found);
    if (!found) return;
    var events = found.api;
    eventBuffer.__subscribed = true;
    try {
      var pending = events.listen("h3-event", function (event) {
        var envelope = event && event.payload;
        if (!envelope || typeof envelope.kind !== "string") return;
        var payload = envelope.payload && typeof envelope.payload === "object" ? envelope.payload : {};
        eventBuffer.push({
          kind: envelope.kind,
          payload: payload,
          ts: typeof envelope.ts === "number" ? envelope.ts : Date.now() / 1000
        });

        if (envelope.kind === "progress") {
          var now = Date.now();
          if (now - lastProgressRecvLog >= 1000) {
            lastProgressRecvLog = now;
            bridgeLog("recv kind=progress downloaded=" + (Number(payload.downloaded) || 0)
              + " id=" + String(payload.id || ""));
          }
        } else if (!recvKindsLogged[envelope.kind]) {
          recvKindsLogged[envelope.kind] = true;
          bridgeLog("recv kind=" + envelope.kind);
        }
      });
      Promise.resolve(pending).then(function (unlisten) {
        listenUnlisten = typeof unlisten === "function" ? unlisten : null;
        listening = listenUnlisten !== null;
        if (listening) {
          bridgeLog("bridge listen=true channel=h3-event api=" + found.name);
        } else {
          eventBuffer.__subscribed = false;
          bridgeLog("bridge listen=false reason=no-unlisten api=" + found.name);
        }
      }).catch(function (error) {
        eventBuffer.__subscribed = false;
        bridgeLog("bridge listen=false reason=rejected api=" + found.name
          + " detail=" + String((error && error.message) || error || ""));
      });
    } catch (error) {
      eventBuffer.__subscribed = false;
      bridgeLog("bridge listen=false reason=throw api=" + found.name
        + " detail=" + String((error && error.message) || error || ""));
    }
  }


  function toPayload(method, values) {
    var names = Object.prototype.hasOwnProperty.call(SIGNATURES, method) ? SIGNATURES[method] : null;
    var payload = {};
    var i = 0;
    if (!names) {
      for (i = 0; i < values.length; i++) payload[String(i)] = values[i];
      return payload;
    }
    for (i = 0; i < names.length && i < values.length; i++) payload[names[i]] = values[i];
    return payload;
  }

  function call(method, values) {
    var invoke = getInvoke();


    if (method === "pollUpdateEvents" && listening) {
      var drained = eventBuffer.splice(0, eventBuffer.length);
      return Promise.resolve({ ok: true, events: drained, pending: eventBuffer.length });
    }
    if (!invoke) {

      return Promise.resolve({ ok: false, errors: ["后台服务尚未就绪，请稍候重试"] });
    }
    var payload = toPayload(method, values);


    if (method === "resolvePrompt" || method === "cancelDownload"
        || method === "retryDownload" || method === "uiLog"
        || method === "pauseDownload" || method === "deleteDownloadTask") {
      var trace = "bridge:invoke method=" + method + " keys=" + Object.keys(payload).join(",");
      if (Object.prototype.hasOwnProperty.call(payload, "promptId")) {
        trace += " prompt_id=" + String(payload.promptId || "");
      }
      if (Object.prototype.hasOwnProperty.call(payload, "taskId")) {
        trace += " task_id=" + String(payload.taskId || "");
      }
      if (Object.prototype.hasOwnProperty.call(payload, "action")) {
        trace += " action=" + String(payload.action || "");
      }
      try { console.log("[h3] " + trace); } catch (ignored) {  }
      if (method !== "uiLog") {
        try { call("uiLog", [trace]); } catch (ignored2) {  }
      }
    }
    function run(command) {
      var result;
      try {
        result = invoke(command, payload);
      } catch (error) {
        return Promise.reject(error);
      }
      return (result && typeof result.then === "function") ? result : Promise.resolve(result);
    }
    var fallback = SNAKE_FALLBACK[method];
    if (!fallback) return run(method);
    return run(method).catch(function (error) {
      var message = String((error && error.message) || error || "");
      if (/command not found|no such command/i.test(message)) return run(fallback);
      throw error;
    });
  }


  var apiProxy = new Proxy({}, {
    get: function (target, name) {
      if (typeof name !== "string") return undefined;
      if (name === "then") return undefined;
      return function () {
        return call(name, Array.prototype.slice.call(arguments));
      };
    },
    has: function () { return true; }
  });

  function install() {
    if (!window.pywebview) window.pywebview = {};
    window.pywebview.api = apiProxy;
    window.pywebview.__h3Bridge = "tauri";
    startEventBridge();
    return true;
  }


  function tryInstall() {
    return getInvoke() ? install() : false;
  }
  function startPolling() {
    var ticks = 0;
    var timer = setInterval(function () {
      if (tryInstall() || ++ticks >= 100) clearInterval(timer);
    }, 50);
  }
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", function () {
      if (!tryInstall()) startPolling();
    });
  } else {
    if (!tryInstall()) startPolling();
  }

  var bridgeTicks = 0;
  var bridgeTimer = setInterval(function () {
    startEventBridge();
    if (listening || ++bridgeTicks >= 100) {
      if (!listening && bridgeTicks >= 100) {
        bridgeLog("bridge listen=false reason=timeout ticks=" + bridgeTicks);
      }
      clearInterval(bridgeTimer);
    }
  }, 50);


  window.__H3_BRIDGE__ = {
    signatures: SIGNATURES,
    toPayload: toPayload,
    invoke: call,
    ready: tryInstall,

    isListening: function () { return listening; },
    pushTestEvent: function (kind, payload) {
      eventBuffer.push({ kind: kind, payload: payload || {}, ts: Date.now() / 1000 });
    }
  };
})();


(function () {
  "use strict";
  var $ = function (id) { return document.getElementById(id); };


  function api() {
    var p = window.pywebview;
    return (p && p.api && typeof p.api.buildCommand === "function") ? p.api : null;
  }


  function lazyApi() {
    return new Proxy({}, {
      get: function (target, name) {
        return function () {
          var real = api();
          if (!real || typeof real[name] !== "function") {
            return Promise.resolve({
              ok: false,
              errors: ["后台服务尚未就绪，请稍候重试"]
            });
          }
          return real[name].apply(real, arguments);
        };
      }
    });
  }


  var memoryTheme = null;
  function getSavedTheme(fallback) {
    try { var v = localStorage.getItem("h3-theme"); return v == null ? fallback : v; }
    catch (e) { return memoryTheme == null ? fallback : memoryTheme; }
  }
  function saveTheme(t) {
    memoryTheme = t;
    try { localStorage.setItem("h3-theme", t); } catch (e) {  }
  }
  function clone(o) { return JSON.parse(JSON.stringify(o)); }
  function esc(s) { return String(s == null ? "" : s).replace(/[&<>"']/g, function (c) { return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]; }); }
  function toast(msg) { var t = $("toast"); t.textContent = msg; t.classList.add("show"); clearTimeout(t._timer); t._timer = setTimeout(function () { t.classList.remove("show"); }, 2400); }

  function uiLog(tag, detail) {
    var line = tag + (detail ? " " + detail : "");
    try { console.log("[h3] " + line); } catch (ignored) {  }
    try {
      var bridge = api();
      if (bridge && typeof bridge.uiLog === "function") {
        Promise.resolve(bridge.uiLog(line)).catch(function () {});
      }
    } catch (ignored2) {  }
  }


  function applyWindowBackdropState(mode, applied, supported) {
    var effective = "off";
    document.documentElement.setAttribute("data-window-backdrop", effective);
  }


  function loadWindowBackdrop(attempt) {
    var a = lazyApi();
    var tries = attempt || 0;
    return a.applyStartupTransparency().then(function (s) {
      if ((!s || s.ok !== true) && tries < 40) {

        return new Promise(function (resolve) {
          setTimeout(function () { resolve(loadWindowBackdrop(tries + 1)); }, 100);
        });
      }
      return a.getWindowTransparency().then(function (r) {
        if (r && r.ok && typeof r.mode === "string")
          applyWindowBackdropState(r.mode, r.applied, r.supported);
        return r;
      }).catch(function () { return null; });
    }).catch(function () { return null; });
  }
  function bindWindowBackdrop() {
    var buttons = document.querySelectorAll(".model-tools button.backdrop-btn");
    if (!buttons.length) return;
    buttons.forEach(function (btn) {
      btn.onclick = function () {
        var want = btn.getAttribute("data-backdrop") || "mica";
        var a = api();
        if (!a || typeof a.setWindowTransparency !== "function") {
          toast("后台服务尚未就绪，请稍候重试");
          return;
        }
        a.setWindowTransparency(want).then(function (r) {
          if (!r || !r.ok) {
            toast(((r && r.errors) || ["设置失败"]).join("；"));
            return;
          }
          applyWindowBackdropState(want, r.applied, r.supported);
          toast(r.applied ? ("已切换窗口材质：" + (BACKDROP_LABELS_JS[want] || want))
                          : "系统不支持窗口材质，已保持实色背景");
        }).catch(function (e) {
          toast("设置窗口材质失败：" + String(e));
        });
      };
    });
    loadWindowBackdrop();
  }


  function layoutVersionBadge() {
    var name = $("tbAppName"), ver = $("tbAppVersion");
    var tag = document.querySelector(".tb-tagline"), bar = $("titleBar");
    if (!name || !ver || !bar) return;
    var nr = name.getBoundingClientRect(), br = bar.getBoundingClientRect();
    ver.style.left = Math.round(nr.right - br.left + 10) + "px";
    if (tag) tag.style.marginLeft = Math.round(ver.offsetWidth + 10) + "px";
  }


  var CLOSE_CONFIRM_TEXT = "有任务正在进行（生成 / 下载），关闭程序会中断任务。确定要关闭吗？";
  var confirmResolve = null;
  var confirmToken = "";
  function confirmDialog(opts) {
    var o = opts || {};
    var dlg = $("confirmDialog");
    $("confirmTitle").textContent = o.title || "确认";
    $("confirmBody").textContent = o.body || "";
    $("confirmOkBtn").textContent = o.okText || "确定";
    $("confirmCancelBtn").textContent = o.cancelText || "取消";
    $("confirmOkBtn").className = "cf-btn" + (o.danger ? " danger" : " primary");


    if (dlg && dlg.open) dlg.close();
    if (confirmResolve) {
      var stale = confirmResolve; confirmResolve = null;
      stale({ accepted: false, stale: true });
    }
    confirmToken = String(o.token || "");
    return new Promise(function (resolve) {
      confirmResolve = resolve;
      if (dlg && !dlg.open) dlg.showModal();
      setTimeout(function () {
        try {
          (o.defaultCancel === false || o.cancelDefault === false
            ? $("confirmOkBtn") : $("confirmCancelBtn")).focus();
        } catch (e) {  }
      }, 0);
    });
  }
  function finishConfirm(value) {
    var dlg = $("confirmDialog");
    if (dlg && dlg.open) dlg.close();
    var resolve = confirmResolve; confirmResolve = null;
    if (resolve) resolve({ accepted: !!value, stale: false });
  }
  function dismissConfirm(token) {
    if (String(token || "") && String(token) === closeConfirmToken) {
      closeConfirmToken = "";
      var cdlg = $("closeConfirmDialog");
      if (cdlg && cdlg.open) cdlg.close();
    }
    if (String(token || "") && String(token) !== confirmToken) return;
    var dlg = $("confirmDialog");
    if (dlg && dlg.open) dlg.close();
    var resolve = confirmResolve; confirmResolve = null;
    if (resolve) resolve({ accepted: false, stale: true });
  }
  function bindConfirmDialog() {
    $("confirmOkBtn").onclick = function () { finishConfirm(true); };
    $("confirmCancelBtn").onclick = function () { finishConfirm(false); };
    $("confirmXBtn").onclick = function () { finishConfirm(false); };
    $("confirmDialog").addEventListener("cancel", function (e) { e.preventDefault(); finishConfirm(false); });
    $("confirmDialog").addEventListener("click", function (e) {
      if (e.target === $("confirmDialog")) finishConfirm(false);
    });
  }


  var closeConfirmToken = "";
  var closeConfirmTrayOk = true;
  function openCloseConfirm(token, trayOkFlag) {
    var dlg = $("closeConfirmDialog");
    if (!dlg) return;
    closeConfirmToken = String(token || "");
    closeConfirmTrayOk = trayOkFlag !== false;
    var trayBtn = $("closeTrayBtn");
    if (trayBtn) {
      trayBtn.hidden = !closeConfirmTrayOk;
      trayBtn.disabled = !closeConfirmTrayOk;
    }
    var queuedTasks = (lastQueueList && Array.isArray(lastQueueList.tasks)) ? lastQueueList.tasks : [];
    var autoCount = queuedTasks.filter(function (task) {
      var st = String(task.status || "");
      return st === "running" || st === "queued";
    }).length;
    var manualCount = queuedTasks.filter(function (task) {
      var st = String(task.status || "");
      return st === "paused" || st === "stopped";
    }).length;
    var bodyText = "";
    if (autoCount > 0) {
      bodyText = "队列已保存，下次启动将自动恢复 " + autoCount + " 个运行中或排队中的任务并继续。";
      if (manualCount > 0) bodyText += "另有 " + manualCount + " 个暂停或停止的任务不会自动开始，需手动操作。";
    } else if (manualCount > 0) {
      bodyText = "队列已保存；" + manualCount + " 个暂停或停止的任务不会自动开始，需手动操作。";
    } else {
      bodyText = "当前没有需要自动恢复的队列任务。";
    }
    bodyText += closeConfirmTrayOk
      ? "选择「最小化到托盘」可让任务在后台继续运行。"
      : "托盘图标未就绪，关闭将直接退出程序。";
    var body = $("closeConfirmBody");
    if (body) body.textContent = bodyText;
    if (!dlg.open) dlg.showModal();
    var focusId = closeConfirmTrayOk ? "closeTrayBtn" : "closeCancelBtn";
    setTimeout(function () { try { $(focusId).focus(); } catch (e) {  } }, 0);
  }
  function cancelCloseConfirm() {
    var token = closeConfirmToken;
    closeConfirmToken = "";
    var dlg = $("closeConfirmDialog");
    if (dlg && dlg.open) dlg.close();
    var real = api();
    if (token && real && real.confirmCloseCancel) {
      try { Promise.resolve(real.confirmCloseCancel(token)).catch(function () {  }); } catch (e) {  }
    }
  }
  function trayFromCloseConfirm() {
    if (!closeConfirmTrayOk) { toast("托盘图标未就绪，无法最小化到托盘"); return; }
    var token = closeConfirmToken;
    closeConfirmToken = "";
    var dlg = $("closeConfirmDialog");
    if (dlg && dlg.open) dlg.close();
    var real = api();
    if (!real) { toast("后台服务尚未就绪，请稍候重试"); return; }
    var release = token
      ? Promise.resolve(real.confirmCloseCancel(token)).catch(function () { return null; })
      : Promise.resolve(null);
    release.then(function () { return real.hideToTray(); }).then(function (r) {
      if (r && r.ok === false) toast(((r && r.errors) || ["最小化到托盘失败"]).join("；"));
    }).catch(function (e) { toast("最小化到托盘失败：" + e); });
  }
  function quitFromCloseConfirm() {
    var token = closeConfirmToken;
    closeConfirmToken = "";
    var dlg = $("closeConfirmDialog");
    if (dlg && dlg.open) dlg.close();
    var real = api(); if (!real) return;
    var req = token ? real.confirmForceClose(token) : real.forceClose();
    Promise.resolve(req).then(function (r) {
      if (r && r.ok === false && token) {
        return Promise.resolve(real.forceClose()).then(function (r2) {
          if (r2 && r2.ok === false) toast(((r2 && r2.errors) || ["退出失败"]).join("；"));
        });
      }
      if (r && r.ok === false) toast(((r && r.errors) || ["退出失败"]).join("；"));
    }).catch(function (e) { toast("退出失败：" + e); });
  }
  function bindCloseConfirmDialog() {
    $("closeCancelBtn").onclick = cancelCloseConfirm;
    $("closeConfirmXBtn").onclick = cancelCloseConfirm;
    $("closeTrayBtn").onclick = trayFromCloseConfirm;
    $("closeQuitBtn").onclick = quitFromCloseConfirm;
    $("closeConfirmDialog").addEventListener("cancel", function (e) { e.preventDefault(); cancelCloseConfirm(); });
    $("closeConfirmDialog").addEventListener("click", function (e) {
      if (e.target === $("closeConfirmDialog")) cancelCloseConfirm();
    });
  }
  var fb = {
    mode: "files", filterKey: "any", multiple: false, resolve: null,
    path: "", parent: "", dirs: [], files: [], selected: {},
    defaultName: "output.webm", filters: []
  };
  function fbSetHint(text) { var h = $("fbHint"); if (h) h.textContent = text || ""; }


  function fbSize(n) {
    var v = Number(n || 0);
    if (!isFinite(v) || v < 0) v = 0;
    if (v < 1024) return Math.round(v) + " B";
    var kb = v / 1024;
    if (kb < 1024) return kb.toFixed(kb < 10 ? 1 : 0) + " KB";
    var mb = kb / 1024;
    if (mb < 1024) return mb.toFixed(1) + " MB";
    return (mb / 1024).toFixed(1) + " GB";
  }
  function fbParent(path) {
    var text = String(path || "");
    var cut = Math.max(text.lastIndexOf("\\"), text.lastIndexOf("/"));
    return cut > 0 ? text.substring(0, cut) : text;
  }
  function fbSelectedPaths() {
    var result = [];
    fb.files.forEach(function (item) { if (fb.selected[item.path]) result.push(item.path); });
    return result;
  }
  function renderFileList() {
    var box = $("fbList"); if (!box) return;
    box.innerHTML = "";
    if (!fb.dirs.length && !fb.files.length) {
      var empty = document.createElement("div"); empty.className = "fb-empty";
      empty.textContent = "此目录没有可显示的条目"; box.appendChild(empty); return;
    }
    fb.dirs.forEach(function (item) {
      var row = document.createElement("div");
      row.className = "fb-item fb-dir" + (fb.selected[item.path] ? " selected" : "");
      row.setAttribute("role", "option"); row.dataset.path = item.path;
      var icon = document.createElement("span"); icon.className = "fb-icon"; icon.textContent = "[+]";
      var name = document.createElement("span"); name.className = "fb-name"; name.textContent = item.name;
      row.appendChild(icon); row.appendChild(name);
      row.onclick = function () {
        if (fb.mode === "folder") { fb.selected = {}; fb.selected[item.path] = true; renderFileList(); }
      };
      row.ondblclick = function () { fbLoad(item.path); };
      box.appendChild(row);
    });
    fb.files.forEach(function (item) {
      var row = document.createElement("div");
      row.className = "fb-item fb-file" + (fb.selected[item.path] ? " selected" : "");
      row.setAttribute("role", "option"); row.dataset.path = item.path;
      if (fb.multiple) {
        var check = document.createElement("input"); check.type = "checkbox";
        check.checked = !!fb.selected[item.path];
        check.onchange = function () {
          if (check.checked) fb.selected[item.path] = true; else delete fb.selected[item.path];
          renderFileList();
        };
        row.appendChild(check);
      }
      var icon = document.createElement("span"); icon.className = "fb-icon"; icon.textContent = "·";
      var name = document.createElement("span"); name.className = "fb-name"; name.textContent = item.name;
      var size = document.createElement("span"); size.className = "fb-size"; size.textContent = fbSize(item.size);
      row.appendChild(icon); row.appendChild(name); row.appendChild(size);
      row.onclick = function (e) {
        if (e.target && e.target.tagName === "INPUT") return;

        if (fb.mode === "folder") return;
        if (!fb.multiple) fb.selected = {};
        fb.selected[item.path] = true;
        if (fb.mode === "save") $("fbName").value = item.name;
        renderFileList();
      };
      box.appendChild(row);
    });
  }
  function fbLoad(path) {
    var a = lazyApi();
    a.listDir(path || ".", fb.filterKey).then(function (r) {
      if (!r || !r.ok) { fbSetHint((r && r.error) || "目录不存在或不可读"); return; }
      fb.path = r.path || String(path || "");
      fb.parent = r.parent || fbParent(fb.path);
      fb.dirs = r.dirs || []; fb.files = r.files || []; fb.selected = {};
      $("fbPath").value = fb.path;
      fbSetHint(r.error || "");
      renderFileList();
    }).catch(function (e) { fbSetHint("读取目录失败：" + e); });
  }
  function closeFileBrowser(result) {
    var dlg = $("fileBrowserDialog");
    if (dlg && dlg.open) dlg.close();
    var resolve = fb.resolve; fb.resolve = null;
    if (resolve) resolve(result || { ok: false });
  }
  function fbConfirm() {
    var a = lazyApi();
    if (fb.mode === "folder") {
      var dirs = Object.keys(fb.selected);
      var chosen = dirs.length ? dirs[0] : fb.path;
      if (!chosen) { fbSetHint("请先选择文件夹"); return; }
      a.rememberDir(chosen);
      closeFileBrowser({ ok: true, path: chosen });
      return;
    }
    if (fb.mode === "save") {
      var name = String($("fbName").value || "").trim();
      if (!name) { fbSetHint("请输入文件名"); return; }
      var absolute = /^[A-Za-z]:[\\/]/.test(name) || name.charAt(0) === "\\" || name.charAt(0) === "/";
      var sep = /[\\/]$/.test(fb.path) ? "" : "\\";
      var target = absolute ? name : String(fb.path || "") + sep + name;
      a.rememberDir(fb.path);
      closeFileBrowser({ ok: true, path: target });
      return;
    }
    var paths = fbSelectedPaths();
    if (!paths.length) { fbSetHint("请先选择文件"); return; }
    a.rememberDir(fb.path);
    closeFileBrowser({ ok: true, paths: paths });
  }
  function fbGo() {
    var raw = String($("fbPath").value || "").trim();
    var a = lazyApi();
    a.normalizePath(raw).then(function (r) {
      if (!r || !r.ok || !r.exists) { fbSetHint((r && r.error) || "路径不存在"); return; }
      var parent = fbParent(r.path);
      fbLoad(r.isDir ? r.path : parent);
      if (!r.isDir) setTimeout(function () { fb.selected[r.path] = true; renderFileList(); }, 150);
    }).catch(function (e) { fbSetHint("定位失败：" + e); });
  }
  function bindFileBrowser() {
    $("fbFilter").onchange = function () { fb.filterKey = this.value; fbLoad(fb.path || "."); };
    $("fbGoBtn").onclick = fbGo;
    $("fbPath").onkeydown = function (e) { if (e.key === "Enter") { e.preventDefault(); fbGo(); } };
    $("fbUpBtn").onclick = function () { if (fb.parent) fbLoad(fb.parent); };
    $("fbOkBtn").onclick = fbConfirm;
    $("fbCancelBtn").onclick = function () { closeFileBrowser({ ok: false }); };
    $("fbCloseBtn").onclick = function () { closeFileBrowser({ ok: false }); };
    $("fileBrowserDialog").addEventListener("cancel", function (e) {
      e.preventDefault(); closeFileBrowser({ ok: false });
    });
  }
  function fileBrowser(opts) {
    var o = opts || {};
    fb.mode = o.mode || "files";
    fb.filterKey = o.filterKey || (fb.mode === "exe" ? "exe" : "any");
    fb.multiple = fb.mode === "files" && !!o.multiple;
    fb.defaultName = o.defaultName || "output.webm";
    fb.selected = {}; fb.dirs = []; fb.files = []; fb.path = ""; fb.parent = "";
    var dlg = $("fileBrowserDialog");
    var titles = { files: "选择文件", folder: "选择文件夹", save: "保存文件", exe: "选择程序" };
    $("fbTitle").textContent = titles[fb.mode] || "选择";
    $("fbSaveRow").style.display = fb.mode === "save" ? "" : "none";
    $("fbName").value = fb.defaultName;
    $("fbFilter").innerHTML = "";
    var a = lazyApi();
    return a.browseConfig().then(function (cfg) {
      fb.filters = (cfg && cfg.filters) || [];
      fb.filters.forEach(function (item) {
        var option = document.createElement("option");
        option.value = item.key; option.textContent = item.label;
        $("fbFilter").appendChild(option);
      });
      $("fbFilter").value = fb.filterKey;
      return new Promise(function (resolve) {
        fb.resolve = resolve;
        if (dlg && !dlg.open) dlg.showModal();
        fbLoad(o.startDir || (cfg && cfg.lastDir) || ".");
        setTimeout(function () { try { $("fbPath").focus(); } catch (e) {} }, 0);
      });
    }).catch(function (e) { return { ok: false, error: String(e) }; });
  }
  function pickFilesJS(filterKey, multiple) {
    return fileBrowser({ mode: "files", filterKey: filterKey || "any", multiple: !!multiple })
      .then(function (r) { return r && r.ok ? { ok: true, paths: r.paths || [] } : { ok: false, paths: [] }; });
  }
  function pickFolderJS() {
    return fileBrowser({ mode: "folder", filterKey: "any" })
      .then(function (r) { return r && r.ok ? { ok: true, path: r.path || "" } : { ok: false, path: "" }; });
  }
  function pickSaveJS(name, filterKey) {
    return fileBrowser({ mode: "save", filterKey: filterKey || "output", defaultName: name || "output.webm" })
      .then(function (r) { return r && r.ok ? { ok: true, path: r.path || "" } : { ok: false, path: "" }; });
  }
  function chooseLocationJS(kind) {
    var isProgram = kind === "program" || /-program$/.test(String(kind || ""));
    return fileBrowser({ mode: isProgram ? "exe" : "folder", filterKey: isProgram ? "exe" : "any" })
      .then(function (r) {
        var paths = (r && r.paths) || [];
        var path = (r && r.path) || (paths.length ? paths[0] : "");
        return r && r.ok && path ? { ok: true, path: path } : { ok: false };
      });
  }
  function pickCliJS() {
    var a = lazyApi();
    return fileBrowser({ mode: "exe", filterKey: "exe" }).then(function (r) {
      var paths = (r && r.paths) || [];
      var path = paths.length ? paths[0] : "";
      if (!r || !r.ok || !path) return { ok: false, errors: ["未选择文件"] };
      return a.pickCli(path);
    });
  }


  var VIDEO_FPS = 24;
  var VAE_CLIP_FRAMES = 17;
  var VIDEO_FRAMES_BASE = 5;
  var VIDEO_MIN_FRAMES = 22;
  var VIDEO_MAX_FRAMES = 345;
  var VIDEO_DEFAULT_FRAMES = 56;
  var VIDEO_MIN_SECONDS = VIDEO_MIN_FRAMES / VIDEO_FPS;
  var VIDEO_MAX_SECONDS = VIDEO_MAX_FRAMES / VIDEO_FPS;


  function seconds_to_frames(seconds) {
    var n = Number(seconds);
    if (!isFinite(n) || n <= 0) return VIDEO_DEFAULT_FRAMES;
    if (n <= VIDEO_MIN_SECONDS) return VIDEO_MIN_FRAMES;
    if (n >= VIDEO_MAX_SECONDS) return VIDEO_MAX_FRAMES;

    var raw = Math.ceil(n * VIDEO_FPS - 1e-9);
    var blocks = Math.ceil((raw - VIDEO_FRAMES_BASE) / VAE_CLIP_FRAMES);
    if (blocks < 1) blocks = 1;
    if (blocks > 20) blocks = 20;
    return Math.min(VIDEO_MAX_FRAMES, Math.max(VIDEO_MIN_FRAMES, VAE_CLIP_FRAMES * blocks + VIDEO_FRAMES_BASE));
  }


  var DURATION_MIN_TEXT = "0.9";
  var DURATION_MAX_TEXT = "14.4";
  function durationInRange(value) {
    if (typeof value === "string" && !value.trim()) return false;
    var n = Number(value);
    return isFinite(n) && n >= 0.9 && n <= 14.4;
  }

  function videoDurationErrors() {
    if (state.mode === "fl2va") {
      return state.segmentDurations.map(function (d, i) {
        return durationInRange(d) ? "" : ("第 " + (i + 1) + " 段时长需在 " + DURATION_MIN_TEXT + "~" + DURATION_MAX_TEXT + " 秒之间");
      }).filter(function (msg) { return !!msg; });
    }
    return durationInRange(state.duration)
      ? []
      : ["时长需在 " + DURATION_MIN_TEXT + "~" + DURATION_MAX_TEXT + " 秒之间"];
  }


  function frames_to_seconds(frames) {
    var n = Number(frames);
    if (!isFinite(n)) return VIDEO_DEFAULT_FRAMES / VIDEO_FPS;
    var clamped = Math.min(VIDEO_MAX_FRAMES, Math.max(VIDEO_MIN_FRAMES, n));
    return clamped / VIDEO_FPS;
  }

  function display_seconds(seconds) {
    var n = Number(seconds);
    return Math.round((isFinite(n) ? n : 0) * 100) / 100;
  }

  var DEFAULT = {
    mode: "t2va", prompts: [""], sharedPrompt: true, output: "output.webm",
    size: "832,480", duration: 2.33, segmentDurations: [], scheduler: 50, seed: 42,
    modelDir: "", gpu: "", keyframes: [], lastImage: "", commonRefAudio: "",
    refImages: [], refVideos: [], refAudios: [], referenceShortEdge: 512,
    referenceVideoShortEdge: 768, loras: [], bakeEnabled: false, bakeModulations: "video",
    roughMode: 0, kvCacheMib: 6144, ramBudget: 0, vramBudget: 0, estimateMemory: false
  };
  var state = clone(DEFAULT);
  var IMAGE_DEFAULT = {
    engine: "image", mode: "t2i", prompt: "", images: [], output: "out.png",
    size: "1024,1024", sizeExplicit: false, steps: 6, seed: 42, batch: 1, modelDir: "models/h3image",
    gpu: "", roughMode: 0, fixedModulations: 1, cacheDir: "", cacheSize: 512,
    ramBudget: 0, vramBudget: 0
  };
  var imageState = clone(IMAGE_DEFAULT);
  var stateByEngine = { video: state, image: imageState };
  var currentEngine = "video";
  var running = false;
  var previewSeq = 0;


  var RUN_LABELS = {
    video: "▶ 运行 MiniMax H3 Video",
    image: "▶ 运行 MiniMax H3 Image"
  };
  var SUBMIT_LABELS = {
    video: "⊕ 提交到队列 · Video",
    image: "⊕ 提交到队列 · Image"
  };
  var previewErrors = { video: [], image: [] };


  var FIELD_FLASH_MS = 2400;
  function segInputAt(n) {
    var list = document.querySelectorAll("#segmentFramesBox input");
    var idx = Number(n) - 1;
    return (idx >= 0 && idx < list.length) ? list[idx] : null;
  }
  function pushIds(list, ids) {
    ids.forEach(function (id) {
      var el = $(id);
      if (el && list.indexOf(el) < 0) list.push(el);
    });
  }
  function pushAll(list, elements) {
    elements.forEach(function (el) { if (el && list.indexOf(el) < 0) list.push(el); });
  }

  function fieldElsForErrors(engine, errors) {
    var els = [];
    (errors || []).forEach(function (err) {
      var t = String(err == null ? "" : err);
      var seg = /第\s*(\d+)\s*段/.exec(t);
      if (engine === "video") {
        if (t.indexOf("未知的工作流类型") >= 0) pushAll(els, Array.prototype.slice.call(document.querySelectorAll(".tab")));
        else if (t.indexOf("至少需要一张关键帧") >= 0) pushIds(els, ["keyframesBox", "lastImage"]);
        else if (t.indexOf("共享提示词模式下") >= 0) pushIds(els, ["promptsBox"]);
        else if (t.indexOf("提示词数量") >= 0) pushIds(els, ["promptsBox", "segmentFramesBox"]);
        else if (t.indexOf("请输入提示词") >= 0) pushIds(els, ["promptsBox"]);
        else if (t.indexOf("输出文件必须") >= 0) pushIds(els, ["output"]);
        else if (t.indexOf("尺寸格式") >= 0 || t.indexOf("宽和高必须是整数") >= 0) pushIds(els, ["sizeW", "sizeH"]);
        else if (t.indexOf("输出宽") >= 0) pushIds(els, ["sizeW"]);
        else if (t.indexOf("输出高") >= 0) pushIds(els, ["sizeH"]);
        else if (t.indexOf("分段帧数数量") >= 0) pushIds(els, ["segmentFramesBox"]);
        else if (t.indexOf("段帧数") >= 0) { var sf = segInputAt(seg ? seg[1] : 1); pushAll(els, [sf]); }
        else if (t.indexOf("帧数") >= 0) pushIds(els, ["duration"]);
        else if (t.indexOf("段时长需在") >= 0) { var sd = segInputAt(seg ? seg[1] : 1); pushAll(els, [sd]); }
        else if (t.indexOf("时长需在") >= 0) pushIds(els, ["duration"]);
        else if (t.indexOf("调度点数") >= 0) pushIds(els, ["scheduler"]);
        else if (t.indexOf("采样种子") >= 0) pushIds(els, ["seed"]);
        else if (t.indexOf("Vulkan 设备索引") >= 0) pushIds(els, ["gpu"]);
        else if (t.indexOf("图片参考最多") >= 0) pushIds(els, ["refImagesBox"]);
        else if (t.indexOf("视频参考最多") >= 0) pushIds(els, ["refVideosBox"]);
        else if (t.indexOf("音频参考最多") >= 0) pushIds(els, ["refAudiosBox"]);
        else if (t.indexOf("图片参考短边") >= 0) pushIds(els, ["referenceShortEdge"]);
        else if (t.indexOf("视频参考短边") >= 0) pushIds(els, ["referenceVideoShortEdge"]);
        else if (t.indexOf("LoRA 强度") >= 0) pushIds(els, ["lorasBox"]);
        else if (t.indexOf("烘焙调制类型") >= 0) pushIds(els, ["bakeType"]);
        else if (t.indexOf("不能同时启用") >= 0) pushIds(els, ["bakeEnabled", "estimateMemory"]);
        else if (t.indexOf("rough-mode") >= 0) pushIds(els, ["roughMode"]);
        else if (t.indexOf("K/V 缓存上限") >= 0) pushIds(els, ["kvCacheMib"]);
        else if (t.indexOf("RAM 预算") >= 0) pushIds(els, ["ramBudget"]);
        else if (t.indexOf("VRAM 预算") >= 0) pushIds(els, ["vramBudget"]);
      } else if (engine === "image") {
        if (t.indexOf("未知的工作方式") >= 0) pushIds(els, ["imgModeTabs"]);
        else if (t.indexOf("请输入提示词") >= 0) pushIds(els, ["imgPrompt"]);
        else if (t.indexOf("输出文件必须") >= 0) pushIds(els, ["imgOutput"]);
        else if (t.indexOf("参考图最多") >= 0) pushIds(els, ["imgRefsBox", "imgAddRefsBtn"]);
        else if (t.indexOf("至少需要 1 张参考图") >= 0) pushIds(els, ["imgRefsBox", "imgAddRefsBtn"]);
        else if (t.indexOf("尺寸格式") >= 0 || t.indexOf("宽和高必须是整数") >= 0) pushIds(els, ["imgSizeW", "imgSizeH"]);
        else if (t.indexOf("输出宽") >= 0) pushIds(els, ["imgSizeW"]);
        else if (t.indexOf("输出高") >= 0) pushIds(els, ["imgSizeH"]);
        else if (t.indexOf("采样种子") >= 0) pushIds(els, ["imgSeed"]);
        else if (t.indexOf("Vulkan 设备索引") >= 0) pushIds(els, ["imgGpu"]);
        else if (t.indexOf("批量（-b）") >= 0) pushIds(els, ["imgBatch"]);
        else if (t.indexOf("去噪步数") >= 0) pushIds(els, ["imgSteps"]);
        else if (t.indexOf("rough-mode") >= 0) pushIds(els, ["imgRoughMode"]);
        else if (t.indexOf("fixed-modulations") >= 0) pushIds(els, ["imgFixedMods"]);
        else if (t.indexOf("缓存上限") >= 0) pushIds(els, ["imgCacheSize"]);
        else if (t.indexOf("--ram-budget") >= 0) pushIds(els, ["imgRamBudget"]);
        else if (t.indexOf("--vram-budget") >= 0) pushIds(els, ["imgVramBudget"]);
      }
    });
    return els.filter(function (el, i) { return els.indexOf(el) === i; });
  }
  function flashFieldEl(el) {
    if (!el || typeof el.classList === "undefined") return;
    if (el._fieldFlashTimer) { clearTimeout(el._fieldFlashTimer); el._fieldFlashTimer = null; }
    el.classList.remove("field-error");
    void el.offsetWidth;
    el.classList.add("field-error");
    el.setAttribute("data-field-error", "1");
    el._fieldFlashTimer = setTimeout(function () {
      el.classList.remove("field-error");
      el.removeAttribute("data-field-error");
      el._fieldFlashTimer = null;
    }, FIELD_FLASH_MS);
  }

  function flashErrorFields(engine, errors) {
    var els = fieldElsForErrors(engine, errors);
    els.forEach(flashFieldEl);
    return els.length;
  }
  function clearFieldFlash() {
    Array.prototype.forEach.call(document.querySelectorAll(".field-error"), function (el) {
      if (el._fieldFlashTimer) { clearTimeout(el._fieldFlashTimer); el._fieldFlashTimer = null; }
      el.classList.remove("field-error");
      el.removeAttribute("data-field-error");
    });
  }

  var activeTaskId = null;
  var activeTaskEngine = "";
  var stopRequested = false;
  var queueTasks = [];
  var lastQueueList = null;

  var loraFiles = [];
  var loraScanRoot = "";
  var skills = [];
  var skillsDir = "";
  var queueRowsKey = "";
  var queueRunningKey = "";
  var queueBackendDriven = false;
  var trayAvailable = true;
  var lastQueueRefreshAt = 0;
  var restoreDispatchDone = false;
  var engLast = { video: null, image: null };


  var RP_TARGETS = {
    video: { panel: "videoRp", title: "videoRpTitle", elapsed: "videoRpElapsed", lines: "videoRpLines" },
    image: { panel: "imgRp", title: "imgRpTitle", elapsed: "imgRpElapsed", lines: "imgRpLines" }
  };
  var rpEngine = "video";
  var rpRunning = false;
  var rpStartedAt = 0;
  var rpHideTimer = null;
  var RP_MAX_LINES = 2;
  var RP_HIDE_MS = 6000;

  function rpIds() { return RP_TARGETS[rpEngine] || RP_TARGETS.video; }

  function rpFmtDuration(seconds) {
    var s = Math.max(0, Math.floor(Number(seconds || 0)));
    var mm = Math.floor(s / 60);
    var ss = s % 60;
    return (mm < 10 ? "0" : "") + mm + ":" + (ss < 10 ? "0" : "") + ss;
  }

  function rpSetElapsed(seconds) {
    var el = $(rpIds().elapsed);
    if (el) el.textContent = rpFmtDuration(seconds);
  }


  function rpShowStart(engine) {
    var next = engine === "image" ? engine : "video";

    if (next !== rpEngine) {
      Object.keys(RP_TARGETS).forEach(function (key) {
        if (key === next) return;
        var other = $(RP_TARGETS[key].panel);
        if (other) other.hidden = true;
      });
    }
    rpEngine = next;
    var ids = rpIds();
    var panel = $(ids.panel);
    if (!panel) return;
    if (rpHideTimer !== null) { clearTimeout(rpHideTimer); rpHideTimer = null; }
    rpRunning = true;
    rpStartedAt = Date.now();
    panel.hidden = false;
    panel.setAttribute("data-state", "running");
    var title = $(ids.title); if (title) title.textContent = "正在生成…";
    var lines = $(ids.lines); if (lines) lines.textContent = "";
    rpSetElapsed(0);
  }


  function rpEnsureVisible() {
    var panel = $(rpIds().panel);
    if (panel && panel.hidden) rpShowStart(rpEngine);
  }


  function rpPushLines(pairs) {
    if (!rpRunning || !Array.isArray(pairs) || !pairs.length) return;
    var box = $(rpIds().lines); if (!box) return;
    pairs.forEach(function (pair) {
      var d = document.createElement("div");
      d.className = "log-" + (pair && pair[0] ? pair[0] : "o");
      d.textContent = (pair && pair[1]) ? String(pair[1]) : "";
      box.appendChild(d);
    });
    while (box.childNodes.length > RP_MAX_LINES) box.removeChild(box.firstChild);
  }

  function rpFinish(result) {
    var ids = rpIds();
    var panel = $(ids.panel);
    if (!panel) return;
    rpRunning = false;
    var code = (result && result.code !== undefined) ? result.code : 0;
    var ok = Number(code) === 0;
    panel.setAttribute("data-state", ok ? "done" : "fail");
    var title = $(ids.title);
    if (title) title.textContent = (ok ? "完成 · 退出码 " : "失败 · 退出码 ") + code;
    var seconds = (result && result.elapsed !== undefined)
      ? rpFmtDuration(result.elapsed)
      : rpFmtDuration((Date.now() - rpStartedAt) / 1000);
    var el = $(ids.elapsed);
    if (el) el.textContent = "耗时 " + seconds;
    if (rpHideTimer !== null) clearTimeout(rpHideTimer);
    rpHideTimer = setTimeout(function () {
      var p = $(ids.panel); if (p) p.hidden = true;
      rpHideTimer = null;
    }, RP_HIDE_MS);
  }

  function rpTick() {
    if (rpRunning) rpSetElapsed((Date.now() - rpStartedAt) / 1000);
  }
  setInterval(rpTick, 1000);

  function segCount() {
    var kf = state.keyframes.filter(function (x) { return String(x || "").trim(); }).length;
    var last = !!(String(state.lastImage || "").trim());
    if (kf === 0) return last ? 1 : 0;
    if (kf === 1) return 1;
    return (kf - 1) + (last ? 1 : 0);
  }

  function normalize() {
    if (["t2va", "fl2va", "ref2va"].indexOf(state.mode) < 0) state.mode = "t2va";
    ["prompts", "segmentDurations", "keyframes", "refImages", "refVideos", "refAudios", "loras"].forEach(function (k) { if (!Array.isArray(state[k])) state[k] = []; });
    if (!state.prompts.length) state.prompts = [""];
    if (["none", "video", "audio", "both"].indexOf(state.bakeModulations) < 0) state.bakeModulations = "video";
    state.loras = state.loras.filter(function (x) { return x && typeof x === "object"; }).map(function (x) { return { path: String(x.path || ""), scale: String(x.scale == null ? "1" : x.scale) }; });


    var oldFrames = Number(state.frames);
    if (state.duration == null || !isFinite(Number(state.duration))) {
      state.duration = isFinite(oldFrames) && oldFrames > 0
        ? frames_to_seconds(oldFrames) : frames_to_seconds(VIDEO_DEFAULT_FRAMES);
    }
    if (!state.segmentDurations.length && Array.isArray(state.segmentFrames)) {
      state.segmentDurations = state.segmentFrames.map(function (v) {
        var n = Number(v);
        if (isFinite(n) && n >= VIDEO_MIN_FRAMES && n <= VIDEO_MAX_FRAMES) return frames_to_seconds(n);
        if (isFinite(n) && n > 0) return n;
        return frames_to_seconds(VIDEO_DEFAULT_FRAMES);
      });
    }
    var s = segCount();
    var defaultSeconds = frames_to_seconds(VIDEO_DEFAULT_FRAMES);
    while (state.segmentDurations.length < s) state.segmentDurations.push(defaultSeconds);
    if (state.segmentDurations.length > s) state.segmentDurations.length = s;
    delete state.frames;
    delete state.segmentFrames;
    if (!state.output) state.output = "output.webm";
  }


  function syncDurationMirror() {
    var frames = seconds_to_frames(state.duration);
    var mirror = $("frames");
    if (mirror) mirror.value = String(frames);
    var hint = $("durationPreview");
    if (hint) {
      var bad = !durationInRange(state.duration);
      hint.textContent = bad
        ? ("时长需在 " + DURATION_MIN_TEXT + "~" + DURATION_MAX_TEXT + " 秒之间")
        : (display_seconds(state.duration) + " 秒 → " + frames + " 帧 / " + display_seconds(frames_to_seconds(frames)) + " 秒");
      hint.style.color = bad ? "var(--danger)" : "";
    }
  }


  var SIZE_PRESETS = [
    { v: "custom", label: "自定义" },
    { v: "640,352", label: "640 × 352（轻量，显存需求最低）" },
    { v: "832,480", label: "832 × 480（默认 / 均衡）" },
    { v: "1280,736", label: "1280 × 736（高清）" },
    { v: "1920,1088", label: "1920 × 1088（超清，显存需求很高）" },
    { v: "1024,1024", label: "1024 × 1024（方形）" },
    { v: "768,768", label: "768 × 768（方形，上游样例）" }
  ];

  function parseSize(s) {
    var parts = String(s == null ? "" : s).split(",");
    if (parts.length !== 2) return null;
    var w = parseInt(parts[0], 10), h = parseInt(parts[1], 10);
    if (!isFinite(w) || !isFinite(h)) return null;
    return { w: w, h: h };
  }
  function snap32(n) {
    var v = Math.round(Number(n) / 32) * 32;
    if (!isFinite(v)) return 32;
    if (v < 32) return 32;
    if (v > 4096) return 4096;
    return v;
  }


  function alignTo32(n, fallback) {
    var v = Number(n);
    if (!isFinite(v) || isNaN(v) || v <= 0) {
      var f = Number(fallback);
      if (isFinite(f) && f > 0) {
        var base = Math.ceil(f / 32) * 32;
        return base < 32 ? 32 : (base > 4096 ? 4096 : base);
      }
      return 32;
    }
    var aligned = Math.ceil(v / 32) * 32;
    if (aligned < 32) aligned = 32;
    if (aligned > 4096) aligned = 4096;
    return aligned;
  }
  function presetValueFor(wh) {
    if (!wh) return "custom";
    var key = wh.w + "," + wh.h;
    for (var i = 0; i < SIZE_PRESETS.length; i++) {
      if (SIZE_PRESETS[i].v === key) return key;
    }
    return "custom";
  }


  function renderSizeControls() {
    var wh = parseSize(state.size);
    var sel = $("sizePreset");
    if (sel) sel.value = presetValueFor(wh);
    var wi = $("sizeW"), hi = $("sizeH");
    if (wi) wi.value = wh ? wh.w : 832;
    if (hi) hi.value = wh ? wh.h : 480;
  }


  function applySize(w, h) {
    state.size = snap32(w) + "," + snap32(h);
    renderAll();
  }


  function applyRatio(rw, rh) {
    var wh = parseSize(state.size) || { w: 832, h: 480 };
    var base = snap32(Math.min(wh.w, wh.h));
    var rshort = Math.min(rw, rh), rlong = Math.max(rw, rh);
    var longPx = base * rlong / rshort;
    if (rw >= rh) applySize(longPx, base);
    else applySize(base, longPx);
  }


  function showSizeAlignHint(id, w, h) {
    var el = $(id); if (!el) return;
    el.textContent = "已自动调整为 32 的倍数：" + w + " × " + h;
    el.style.display = "block";
  }
  function alignCustomVideoSize(which, commit) {
    var wh = parseSize(state.size) || { w: 832, h: 480 };
    var rawW = which === "w" ? $("sizeW").value : wh.w;
    var rawH = which === "h" ? $("sizeH").value : wh.h;
    var w = alignTo32(rawW, wh.w), h = alignTo32(rawH, wh.h);
    state.size = w + "," + h;
    if (commit) {
      renderAll();
      showSizeAlignHint("sizeAlignHint", w, h);
    } else {
      schedulePreview();
    }
  }
  function alignCustomImageSize(which, commit) {
    var wh = parseSize(imageState.size) || { w: 1024, h: 1024 };
    var rawW = which === "w" ? $("imgSizeW").value : wh.w;
    var rawH = which === "h" ? $("imgSizeH").value : wh.h;
    var w = alignTo32(rawW, wh.w), h = alignTo32(rawH, wh.h);
    imageState.size = w + "," + h;
    imageState.sizeExplicit = true;
    updateImageSizeHint();
    if (commit) {
      $("imgSizeW").value = String(w);
      $("imgSizeH").value = String(h);
      showSizeAlignHint("imgSizeAlignHint", w, h);
      updatePreview();
    } else {
      schedulePreview();
    }
  }

  function renderPrompts() {
    var box = $("promptsBox"); box.innerHTML = "";
    var shared = state.mode === "fl2va" && state.sharedPrompt;
    var list = shared ? [state.prompts[0] || ""] : state.prompts;
    list.forEach(function (p, i) {
      var wrap = document.createElement("div"); wrap.className = "field prompt-field";
      var labelText = (state.mode === "fl2va" && !shared) ? ("第 " + (i + 1) + " 段提示词") : (list.length > 1 ? ("提示词 " + (i + 1)) : "提示词 / Prompt");
      var head = document.createElement("div"); head.className = "label-row";
      var lab = document.createElement("label");
      lab.textContent = labelText;
      var expand = document.createElement("button");
      expand.type = "button"; expand.className = "mini ghost"; expand.textContent = "⤢ 放大编辑";
      expand.title = "放大编辑提示词"; expand.setAttribute("aria-label", "放大编辑" + labelText);
      var ta = document.createElement("textarea"); ta.value = p; ta.rows = 9;
      ta.className = "prompt-main";
      ta.placeholder = "描述画面与声音，例如：A red ceramic teapot slowly rotates on a pale oak table in daylight.";
      ta.oninput = function () {
        if (shared) state.prompts[0] = ta.value; else state.prompts[i] = ta.value;
        schedulePreview();
      };
      expand.onclick = function () { openPromptZoom(ta, labelText); };
      ta.addEventListener("dblclick", function (e) {
        if (isBlankDblclick(ta, e)) openPromptZoom(ta, labelText);
      });
      head.appendChild(lab); head.appendChild(expand);
      wrap.appendChild(head); wrap.appendChild(ta);
      var zoomHint = document.createElement("div"); zoomHint.className = "hint";
      zoomHint.textContent = "双击输入框空白区域可放大编辑";
      wrap.appendChild(zoomHint);
      if (!shared && list.length > 1) {
        var del = document.createElement("button"); del.className = "mini danger"; del.textContent = "删除";
        del.style.marginTop = "6px";
        del.onclick = function () { state.prompts.splice(i, 1); normalize(); renderAll(); };
        wrap.appendChild(del);
      }
      box.appendChild(wrap);
    });
    $("addPromptBtn").style.display = (state.mode === "fl2va" && state.sharedPrompt) ? "none" : "";
  }

  function renderSimpleList(hostId, arr, labelPrefix, onPick) {
    var box = $(hostId); box.innerHTML = "";
    if (!arr.length) { var e = document.createElement("div"); e.className = "list-empty"; e.textContent = "尚未添加"; box.appendChild(e); return; }
    arr.forEach(function (v, i) {
      var row = document.createElement("div"); row.className = "item";
      var idx = document.createElement("span"); idx.className = "idx"; idx.textContent = labelPrefix + (i + 1);
      var path = document.createElement("span"); path.className = "path"; path.textContent = v; path.title = v;
      var pick = document.createElement("button"); pick.className = "mini"; pick.textContent = "更换";
      pick.onclick = function () { onPick(i); };
      var del = document.createElement("button"); del.className = "mini danger"; del.textContent = "×";
      del.onclick = function () { arr.splice(i, 1); normalize(); renderAll(); };
      row.appendChild(idx); row.appendChild(path); row.appendChild(pick); row.appendChild(del);
      box.appendChild(row);
    });
  }

  function pickInto(arr, index, filterKey, multiple) {
    pickFilesJS(filterKey, multiple).then(function (r) {
      if (!r.ok || !r.paths || !r.paths.length) return;
      if (index === -1) arr.push.apply(arr, r.paths); else arr[index] = r.paths[0];
      normalize(); renderAll();
    });
  }

  function pickSingle(key, filterKey) {
    pickFilesJS(filterKey, false).then(function (r) {
      if (r.ok && r.paths && r.paths.length) { state[key] = r.paths[0]; normalize(); renderAll(); }
    });
  }

  function renderKeyframes() {
    renderSimpleList("keyframesBox", state.keyframes, "关键帧 ", function (i) { pickInto(state.keyframes, i, "image", false); });
  }
  function renderRefs() {
    renderSimpleList("refImagesBox", state.refImages, "图片 ", function (i) { pickInto(state.refImages, i, "image", false); });
    renderSimpleList("refVideosBox", state.refVideos, "视频 ", function (i) { pickInto(state.refVideos, i, "video", false); });
    renderSimpleList("refAudiosBox", state.refAudios, "音频 ", function (i) { pickInto(state.refAudios, i, "audio", false); });
  }
  function renderSegments() {
    var box = $("segmentFramesBox"); box.innerHTML = "";
    var s = segCount();
    if (!s) { var e = document.createElement("div"); e.className = "list-empty"; e.textContent = "请先添加关键帧或最终帧"; box.appendChild(e); return; }
    for (var i = 0; i < s; i++) {
      var row = document.createElement("div"); row.className = "item";
      var lab = document.createElement("span"); lab.className = "idx"; lab.textContent = "第 " + (i + 1) + " 段";
      var inp = document.createElement("input"); inp.type = "number"; inp.step = "0.1"; inp.min = "0.9"; inp.max = "14.4";
      inp.value = state.segmentDurations[i] == null ? frames_to_seconds(VIDEO_DEFAULT_FRAMES) : state.segmentDurations[i];
      inp.title = "填秒数，自动换算为帧数";
      var segHint = document.createElement("span"); segHint.className = "hint";
      var refreshSegHint = function (idx, el) {
        var bad = !durationInRange(state.segmentDurations[idx]);
        if (bad) {
          el.textContent = "第 " + (idx + 1) + " 段需在 " + DURATION_MIN_TEXT + "~" + DURATION_MAX_TEXT + " 秒之间";
          el.style.color = "var(--danger)";
          return;
        }
        var f = seconds_to_frames(state.segmentDurations[idx]);
        el.textContent = "→ " + f + " 帧 / " + display_seconds(frames_to_seconds(f)) + " 秒";
        el.style.color = "";
      };
      refreshSegHint(i, segHint);
      (function (idx, el, hintEl) {
        el.oninput = function () {
          state.segmentDurations[idx] = el.value;
          refreshSegHint(idx, hintEl);
          schedulePreview();
        };
      })(i, inp, segHint);
      row.appendChild(lab); row.appendChild(inp); row.appendChild(segHint); box.appendChild(row);
    }
  }
  function renderLoras() {
    var box = $("lorasBox"); box.innerHTML = "";
    if (!state.loras.length) { var e = document.createElement("div"); e.className = "list-empty"; e.textContent = "未加载 LoRA"; box.appendChild(e); }
    state.loras.forEach(function (item, i) {
      var row = document.createElement("div"); row.className = "item";
      var path = document.createElement("span"); path.className = "path"; path.textContent = item.path || "未选择文件"; path.title = item.path;
      var pick = document.createElement("button"); pick.className = "mini"; pick.textContent = "选择";
      (function (idx) { pick.onclick = function () {
        pickFilesJS("lora", false).then(function (r) { if (r.ok && r.paths && r.paths.length) { state.loras[idx].path = r.paths[0]; normalize(); renderAll(); } });
      }; })(i);
      var scale = document.createElement("input"); scale.type = "number"; scale.step = "0.1"; scale.min = "0.01";
      scale.style.width = "84px"; scale.value = item.scale; scale.title = "强度（与 LoRA 顺序对应）";
      (function (idx, el) { el.oninput = function () { state.loras[idx].scale = el.value; schedulePreview(); }; })(i, scale);
      var del = document.createElement("button"); del.className = "mini danger"; del.textContent = "×";
      del.onclick = function () { state.loras.splice(i, 1); normalize(); renderAll(); };
      row.appendChild(path); row.appendChild(pick); row.appendChild(scale); row.appendChild(del);
      box.appendChild(row);
    });
    var hint = $("loraCountHint");
    if (hint) hint.textContent = state.loras.length ? ("已添加 " + state.loras.length + " 个 LoRA") : "尚未添加 LoRA";
    renderLoraQuickOptions();
  }


  function pathBaseName(path) {
    var s = String(path || "");
    var parts = s.split(/[\\/]/);
    return parts.length ? parts[parts.length - 1] : s;
  }
  function renderLoraQuickOptions() {
    var sel = $("loraQuick"); if (!sel) return;
    var cur = {};
    (state.loras || []).forEach(function (l) { if (l && l.path) cur[String(l.path).toLowerCase()] = 1; });
    var opts = ['<option value="">— 扫描模型目录中的 LoRA 文件（' + loraFiles.length + ' 个）—</option>'];
    loraFiles.forEach(function (f, i) {
      var p = String((f && f.path) || "");
      var dup = !!cur[p.toLowerCase()];
      var label = (f.folder ? f.folder + "/" + f.name : f.name) + " · " + fmtSize(f.sizeBytes || 0) + (dup ? "（已添加）" : "");
      opts.push('<option value="' + i + '"' + (dup ? " disabled" : "") + ">" + esc(label) + "</option>");
    });
    sel.innerHTML = opts.join("");
    sel.value = "";
  }
  function addLoraPath(path, quiet) {
    var p = String(path || "").trim();
    if (!p) return false;
    if ((state.loras || []).some(function (l) { return String(l.path || "").toLowerCase() === p.toLowerCase(); })) {
      if (!quiet) toast("该 LoRA 已在列表中");
      return false;
    }
    state.loras.push({ path: p, scale: "1" });
    normalize();
    renderAll();
    if (!quiet) toast("已添加 LoRA：" + pathBaseName(p));
    return true;
  }
  function refreshLoraScan(showToast) {
    var a = lazyApi(); if (!a || typeof a.scanLoras !== "function") return Promise.resolve([]);
    return a.scanLoras("models").then(function (r) {
      loraFiles = (r && r.ok && Array.isArray(r.files)) ? r.files : [];
      loraScanRoot = (r && r.root) || "";
      renderLoraQuickOptions();
      renderAssetLoras();
      updateAssetModelCount();
      if (showToast) toast("已扫描到 " + loraFiles.length + " 个 LoRA 文件");
      return loraFiles;
    }).catch(function () { loraFiles = []; renderLoraQuickOptions(); renderAssetLoras(); return []; });
  }

  function bind(id, key, event) {
    var el = $(id); if (!el) return;
    el[event || "oninput"] = function () {
      state[key] = el.type === "checkbox" ? el.checked : el.value;
      if (key === "bakeEnabled") $("bakeTypeField").style.display = state[key] ? "" : "none";
      schedulePreview();
    };
  }

  function renderAll() {
    var boot = $("bootStatus"); if (boot) boot.style.display = "none";
    document.querySelectorAll(".tab").forEach(function (b) { b.classList.toggle("active", b.dataset.mode === state.mode); });
    $("fl2vaCard").style.display = state.mode === "fl2va" ? "" : "none";
    $("ref2vaCard").style.display = state.mode === "ref2va" ? "" : "none";
    $("framesField").style.display = state.mode === "fl2va" ? "none" : "";
    $("sharedPrompt").checked = !!state.sharedPrompt;
    $("output").value = state.output;
    $("size").value = state.size;
    renderSizeControls();
    $("duration").value = state.duration;
    syncDurationMirror();
    $("scheduler").value = state.scheduler;
    $("seed").value = state.seed;
    $("gpu").value = state.gpu;
    $("modelDir").value = state.modelDir;
    $("lastImage").value = state.lastImage;
    $("commonRefAudio").value = state.commonRefAudio;
    $("referenceShortEdge").value = state.referenceShortEdge;
    $("referenceVideoShortEdge").value = state.referenceVideoShortEdge;
    $("bakeEnabled").checked = !!state.bakeEnabled;
    $("bakeTypeField").style.display = state.bakeEnabled ? "" : "none";
    $("bakeType").value = state.bakeModulations;
    $("roughMode").value = String(state.roughMode);
    $("kvCacheMib").value = state.kvCacheMib;
    $("ramBudget").value = state.ramBudget;
    $("vramBudget").value = state.vramBudget;
    $("estimateMemory").checked = !!state.estimateMemory;
    renderPrompts(); renderKeyframes(); renderRefs(); renderSegments(); renderLoras();
    updateTaskIntro();
    syncTaskCtxUi();
    updatePreview();
  }

  function schedulePreview() {
    clearTimeout(schedulePreview._t);
    schedulePreview._t = setTimeout(updatePreview, 80);
  }


  function mergeLoadedConfig(incoming) {
    var next = clone(DEFAULT);
    var cfg = incoming && typeof incoming === "object" ? incoming : {};
    if (!("duration" in cfg) && "frames" in cfg) delete next.duration;
    if (!("segmentDurations" in cfg) && "segmentFrames" in cfg) delete next.segmentDurations;
    return Object.assign(next, cfg);
  }

  function videoConfig() {
    var cfg = clone(state);
    cfg.frames = seconds_to_frames(state.duration);
    cfg.segmentFrames = state.segmentDurations.map(function (d) { return seconds_to_frames(d); });
    delete cfg.duration;
    delete cfg.segmentDurations;
    return cfg;
  }
  function currentCfg() {
    if (currentEngine === "image") return clone(imageConfig());
    return videoConfig();
  }
  function previewEls() {
    if (currentEngine === "image") return { pre: $("imgCmdPreview"), box: $("imgNotice"), run: $("imgRunBtn") };
    return { pre: $("cmdPreview"), box: $("notice"), run: $("runBtn") };
  }
  function updatePreview() {
    var a = api(); if (!a) return;
    var seq = ++previewSeq;
    var previewEngine = currentEngine;
    var els = previewEls();
    a.buildCommand(currentCfg()).then(function (r) {
      if (seq !== previewSeq) return;

      var durationErrors = previewEngine === "video" ? videoDurationErrors() : [];
      var errors = ((r && r.errors) || []).concat(durationErrors);

      previewErrors[previewEngine] = errors;
      if (!errors.length) clearFieldFlash();
      if (els.pre) els.pre.textContent = r.preview || "";
      var box = els.box; if (!box) return;
      if (errors.length) {
        box.style.display = "block"; box.className = "notice err";
        box.innerHTML = "<b>参数校验未通过：</b><ul style='margin:6px 0 0;padding-left:20px'>" + errors.map(function (e) { return "<li>" + esc(e) + "</li>"; }).join("") + "</ul>";
      } else if (r.warnings && r.warnings.length) {
        box.style.display = "block"; box.className = "notice warn";
        box.innerHTML = "提示：" + r.warnings.map(esc).join("；");
      } else { box.style.display = "none"; }

      syncButtons();
    }).catch(function () {});
  }


  function imageConfig() {
    var wh = parseSize(imageState.size) || { w: 1024, h: 1024 };


    var followReference = imageState.mode === "edit" && imageState.images.length > 0 && !imageState.sizeExplicit;
    return {
      engine: "image", mode: imageState.mode, prompt: imageState.prompt,
      output: imageState.output, images: imageState.images.slice(),
      size: followReference ? "" : (wh.w + "," + wh.h),
      sizeExplicit: !!imageState.sizeExplicit,
      steps: imageState.steps, seed: imageState.seed,
      batch: imageState.batch, modelDir: imageState.modelDir, gpu: imageState.gpu,
      roughMode: imageState.roughMode, fixedModulations: imageState.fixedModulations,
      cacheDir: imageState.cacheDir, cacheSize: imageState.cacheSize,
      ramBudget: imageState.ramBudget, vramBudget: imageState.vramBudget
    };
  }
  function setEngine(engine) {
    var key = engine === "image" ? engine : "video";
    currentEngine = key;
    document.querySelectorAll(".model-tab").forEach(function (b) {
      var on = b.dataset.engine === key;
      b.classList.toggle("active", on);
      b.setAttribute("aria-selected", on ? "true" : "false");
    });

    document.querySelectorAll("#minNav .min-task").forEach(function (b) {
      var on = b.getAttribute("data-min-engine") === key;
      b.classList.toggle("active", on);
      b.setAttribute("aria-pressed", on ? "true" : "false");
    });
    var crumb = $("minCrumbText");
    if (crumb) crumb.textContent = key === "image"
      ? "图像生成 · MiniMax H3 Image" : "视频生成 · MiniMax H3 Video";
    ["video", "image"].forEach(function (e) {
      var page = $("page-" + e);
      if (page) page.hidden = (e !== key);
    });

    refreshCliInfo(key);
    if (vulkanRetry) vulkanRetry(key);
    updateTaskIntro();
    syncTaskCtxUi();
    updatePreview();
  }
  function bindModelTabs() {
    var tabs = document.querySelectorAll(".model-tab");
    tabs.forEach(function (b) { b.onclick = function () { setEngine(b.dataset.engine); }; });
    var nav = $("modelTabs");
    if (nav) nav.addEventListener("keydown", function (e) {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      var list = Array.prototype.slice.call(tabs);
      var idx = list.findIndex(function (b) { return b.dataset.engine === currentEngine; });
      idx = (idx + (e.key === "ArrowRight" ? 1 : list.length - 1)) % list.length;
      setEngine(list[idx].dataset.engine);
      try { list[idx].focus(); } catch (err) {}
    });
  }


  function updateImageSizeHint() {
    var el = $("imgSizeHint"); if (!el) return;
    var isEdit = imageState.mode === "edit";
    if (isEdit && !imageState.images.length) {
      el.textContent = "编辑模式：需添加至少 1 张参考图；添加后默认跟随参考图原图尺寸（-s 可手动指定）";
    } else if (isEdit && !imageState.sizeExplicit) {
      el.textContent = "编辑模式：分辨率跟随参考图原图（不传 -s）";
    } else if (isEdit) {
      el.textContent = "编辑模式：已手动指定尺寸，将按此尺寸生成（可能缩放参考图）";
    } else {
      el.textContent = "文生图：按指定尺寸生成（-s）";
    }
  }

  function syncImageModeTabs() {
    var active = imageState.mode === "edit" ? "edit" : "t2i";
    document.querySelectorAll("#imgModeTabs .img-mode-tab").forEach(function (b) {
      var on = b.getAttribute("data-img-mode") === active;
      b.classList.toggle("active", on);
      b.setAttribute("aria-selected", on ? "true" : "false");
      b.tabIndex = on ? 0 : -1;
    });
  }

  function setImageMode(mode) {
    var next = mode === "edit" ? "edit" : "t2i";
    if (imageState.mode === next) { syncImageModeTabs(); return; }
    imageState.mode = next;
    syncImageModeTabs();
    updateImageSizeHint();
    updateTaskIntro();
    syncTaskCtxUi();
    schedulePreview();
  }

  function renderImageRefs() {
    var box = $("imgRefsBox"); if (!box) return;
    box.innerHTML = "";
    if (!imageState.images.length) {
      var empty = document.createElement("div"); empty.className = "list-empty";
      empty.textContent = "尚未添加参考图（0/10）"; box.appendChild(empty);
      updateImageSizeHint(); return;
    }
    imageState.images.forEach(function (p, i) {
      var row = document.createElement("div"); row.className = "item";
      var idx = document.createElement("span"); idx.className = "idx"; idx.textContent = "参考 " + (i + 1);
      var path = document.createElement("span"); path.className = "path"; path.textContent = p; path.title = p;
      var del = document.createElement("button"); del.className = "mini danger"; del.textContent = "×";
      del.onclick = function () { imageState.images.splice(i, 1); renderImageRefs(); schedulePreview(); };
      row.appendChild(idx); row.appendChild(path); row.appendChild(del); box.appendChild(row);
    });
    updateImageSizeHint();
  }
  function renderImageAll() {
    $("imgPrompt").value = imageState.prompt;
    $("imgOutput").value = imageState.output;
    $("imgSizeW").value = (parseSize(imageState.size) || { w: 1024 }).w;
    $("imgSizeH").value = (parseSize(imageState.size) || { h: 1024 }).h;
    $("imgSteps").value = imageState.steps; $("imgSeed").value = imageState.seed;
    $("imgBatch").value = imageState.batch; $("imgModelDir").value = imageState.modelDir;
    $("imgGpu").value = imageState.gpu; $("imgRoughMode").value = String(imageState.roughMode);
    $("imgFixedMods").value = String(imageState.fixedModulations);
    $("imgCacheDir").value = imageState.cacheDir; $("imgCacheSize").value = imageState.cacheSize;
    $("imgRamBudget").value = imageState.ramBudget; $("imgVramBudget").value = imageState.vramBudget;
    syncImageModeTabs();
    renderImageRefs();
    updateTaskIntro();
    syncTaskCtxUi();
    schedulePreview();
  }
  function bindImage() {
    $("imgPrompt").oninput = function () { imageState.prompt = this.value; schedulePreview(); };
    document.querySelectorAll("#imgModeTabs .img-mode-tab").forEach(function (b) {
      b.onclick = function () { setImageMode(b.getAttribute("data-img-mode")); };
    });
    var imgModeNav = $("imgModeTabs");
    if (imgModeNav) imgModeNav.addEventListener("keydown", function (e) {
      if (["ArrowLeft", "ArrowRight", "Home", "End"].indexOf(e.key) < 0) return;
      var btns = Array.prototype.slice.call(imgModeNav.querySelectorAll(".img-mode-tab"));
      if (!btns.length) return;
      var cur = btns.findIndex(function (b) { return b.classList.contains("active"); });
      if (cur < 0) cur = 0;
      var next = cur;
      if (e.key === "ArrowRight") next = (cur + 1) % btns.length;
      else if (e.key === "ArrowLeft") next = (cur + btns.length - 1) % btns.length;
      else if (e.key === "Home") next = 0;
      else if (e.key === "End") next = btns.length - 1;
      e.preventDefault();
      var target = btns[next];
      setImageMode(target.getAttribute("data-img-mode"));
      try { target.focus(); } catch (err) {  }
    });
    $("imgOutput").oninput = function () { imageState.output = this.value; schedulePreview(); };

    $("imgSizeW").oninput = function () { alignCustomImageSize("w", false); };
    $("imgSizeH").oninput = function () { alignCustomImageSize("h", false); };
    $("imgSizeW").onchange = function () { alignCustomImageSize("w", true); };
    $("imgSizeH").onchange = function () { alignCustomImageSize("h", true); };
    function numBind(id, key) { var el = $(id); if (el) el.oninput = function () { imageState[key] = this.value; schedulePreview(); }; }
    numBind("imgSteps", "steps"); numBind("imgSeed", "seed"); numBind("imgBatch", "batch");
    numBind("imgCacheSize", "cacheSize"); numBind("imgRamBudget", "ramBudget"); numBind("imgVramBudget", "vramBudget");
    $("imgModelDir").oninput = function () { imageState.modelDir = this.value; schedulePreview(); };
    $("imgGpu").onchange = function () { imageState.gpu = this.value; schedulePreview(); };
    $("imgRoughMode").onchange = function () { imageState.roughMode = this.value; schedulePreview(); };
    $("imgFixedMods").onchange = function () { imageState.fixedModulations = this.value; schedulePreview(); };
    $("imgCacheDir").oninput = function () { imageState.cacheDir = this.value; schedulePreview(); };
    $("imgAddRefsBtn").onclick = function () {
      pickFilesJS("image", true).then(function (r) {
        if (r.ok && r.paths && r.paths.length) {
          r.paths.forEach(function (p) { if (imageState.images.length < 10) imageState.images.push(p); });
          if (r.paths.length + imageState.images.length > 10) toast("参考图最多 10 张，已截断");
          renderImageRefs(); schedulePreview();
        }
      });
    };
    $("imgPickOutputBtn").onclick = function () {
      pickSaveJS(imageState.output || "out.png", "image").then(function (r) { if (r.ok) { imageState.output = r.path; renderImageAll(); } });
    };
    $("imgPickModelBtn").onclick = function () { pickFolderJS().then(function (r) { if (r.ok) { imageState.modelDir = r.path; renderImageAll(); } }); };
    $("imgPickCacheBtn").onclick = function () { pickFolderJS().then(function (r) { if (r.ok) { imageState.cacheDir = r.path; renderImageAll(); } }); };
    $("imgRunBtn").onclick = function () { runOrSubmit("image"); };
    if ($("wbQueueImageBtn")) $("wbQueueImageBtn").onclick = function () { submitToQueue("image"); };
    $("imgStopBtn").onclick = function () { stopRequested = true; a_stop(); };
    $("imgHelpBtn").onclick = function () { showEngineHelp("image"); };
    $("imgCheckBtn").onclick = function () { checkEngineNow("image"); };
    $("imgManageBtn").onclick = function () { openUpdateDialog("image"); };
  }

  function a_stop() {
    var a = api(); if (!a) return;
    a.stopProcess().then(function (r) { toast(r.ok ? "已发送停止请求" : (r.errors || ["停止失败"]).join("；")); });
  }
  function showEngineHelp(engine) {
    var a = api(); if (!a) return;
    $("helpText").textContent = "加载中…"; $("helpDialog").showModal();
    a.showHelp(engine).then(function (r) { $("helpText").textContent = r.text || "(无输出)"; });
  }
  function checkEngineNow(engine) {
    var a = api(); if (!a) return;
    toast("正在检查…");
    a.checkNowEngine(engine).then(function (r) {
      toast(r.ok ? "检查完成" : (r.errors || ["检查失败"]).join("；"));
      refreshEngineStatus(engine);
      refreshCliInfo(engine);
    });
  }
  function refreshEngineStatus(engine) {
    var a = api(); if (!a) return;
    a.getEngineState(engine).then(function (r) {
      if (!r || !r.ok) return;
      var info0 = $("videoStatusInfo"), info = $("imgStatusInfo");
      var text = "CLI 版本：" + (r.program && (r.program.local || r.program.remote) || "—")
        + " · 模型：" + modelStatusLabel(r.models && r.models.status)
        + " · 源：" + (r.source === "modelscope" ? "ModelScope" : "HuggingFace");
      if (engine === "video" && info0) info0.textContent = text;
      if (engine === "image" && info) info.textContent = text;
    });
  }


  function refreshCliInfo(engine) {
    var key = engine === "image" ? engine : "video";
    var a = api(); if (!a || typeof a.getCliInfo !== "function") return;
    return a.getCliInfo(key).then(function (info) {
      if (!info || !info.ok) return info;
      var path = $("cliPath"), cfg = $("cfgPath"), hint = $("cliStatusHint");
      if (path) path.textContent = info.path || "—";
      if (cfg) cfg.textContent = info.configPath || "—";
      var cfg2 = $("cfgPathSettings");
      if (cfg2) cfg2.textContent = info.configPath || "—";
      var exists = !!info.exists;
      if (hint) {
        hint.textContent = exists
          ? "当前引擎程序已就绪：" + (info.path || "")
          : "当前引擎程序未就绪：请在“更新与模型”下载对应引擎程序，或点击“更换”选择 exe";
        hint.className = "hint" + (exists ? "" : " cli-missing");
      }
      uiLog("cli:status engine=" + key + " exists=" + exists
        + " path=" + (info.path || "") + " cliDir=" + (info.cliDir || ""));
      return info;
    }).catch(function () { return null; });
  }

  var vulkanRetry = null;
  function openUpdateDialog(engine) {

    upd.currentEngine = engine || "video";
    setPage("models");
    loadAllEngines();
    loadGithubMirror();
    var target = engine === "image" ? "#cardImage" : "#cardVideo";
    setTimeout(function () { if (appPage === "models") ctxJumpTo(target); }, 80);
  }

  function cfgForEngine(engine) {
    if (engine === "image") return clone(imageConfig());
    return videoConfig();
  }


  function syncButtons() {
    ["video", "image"].forEach(function (engine) {
      var id = engine === "video" ? "runBtn" : "imgRunBtn";
      var btn = $(id); if (!btn) return;
      btn.textContent = running ? SUBMIT_LABELS[engine] : RUN_LABELS[engine];
      var invalid = (previewErrors[engine] || []).length > 0;

      btn.disabled = invalid;
    });
    $("stopBtn").disabled = !running;
    $("estimateBtn").disabled = running;
    if (running) $("statusText").textContent = "正在运行…";
  }


  function hasPendingQueueWork() {
    if (!lastQueueList || !Array.isArray(lastQueueList.tasks)) return false;
    return lastQueueList.tasks.some(function (task) {
      var st = String((task && task.status) || "");
      return st === "queued" || st === "paused" || st === "running";
    });
  }
  function runOrSubmit(engine) {
    if (running || (queueBackendDriven && hasPendingQueueWork())) { submitToQueue(engine); return; }
    doRun(false, engine);
  }


  function bindRunErrorFlash(engine, id) {
    var btn = $(id); if (!btn) return;
    function attempt() {
      if (!btn.disabled) return;
      var errs = (previewErrors[engine] || []).slice();
      if (engine === "video") {
        videoDurationErrors().forEach(function (e) { if (errs.indexOf(e) < 0) errs.push(e); });
      }
      if (!errs.length) return;
      flashErrorFields(engine, errs);
      toast("参数校验未通过：" + errs[0]);
    }
    btn.addEventListener("pointerdown", attempt);
    btn.addEventListener("click", attempt);
  }
  function bindAllRunErrorFlash() {
    bindRunErrorFlash("video", "runBtn");
    bindRunErrorFlash("image", "imgRunBtn");
    bindRunErrorFlash("video", "estimateBtn");
  }


  function rejectDurationIfInvalid(engine) {
    if (engine !== "video") return [];
    var errs = videoDurationErrors();
    if (errs.length) {
      previewErrors.video = errs;
      flashErrorFields("video", errs);
      toast(errs.join("；"));
      syncButtons();
      updatePreview();
    }
    return errs;
  }
  function submitToQueue(engine) {

    var a = lazyApi();
    if (rejectDurationIfInvalid(engine).length) return Promise.resolve({ ok: false });
    if ((previewErrors[engine] || []).length) {
      flashErrorFields(engine, previewErrors[engine]);
      toast("参数校验未通过，不能提交队列");
      return Promise.resolve({ ok: false });
    }

    var cfg = cfgForEngine(engine);
    return a.queueEnqueue(cfg).then(function (r) {
      if (!r || !r.ok) {
        toast(((r && r.errors) || ["提交失败"]).join("；"));
        return r || { ok: false };
      }
      toast("已加入队列，当前第 " + (r.position || 1) + " 位");
      uiLog("queue:enqueue engine=" + engine + " id=" + String(r.id || ""));
      refreshQueue();
      return r;
    }).catch(function (error) {
      toast("提交队列异常：" + String(error));
      return { ok: false };
    });
  }

  function doRun(estimate, engine) {
    if (running) return;
    var a = api(); if (!a) return;
    if (rejectDurationIfInvalid(engine).length) return;

    if ((previewErrors[engine] || []).length) {
      flashErrorFields(engine, previewErrors[engine]);
      toast("参数校验未通过，不能运行：" + previewErrors[engine][0]);
      return;
    }
    var cfg = currentCfg();
    if (estimate) cfg.estimateMemory = true;
    a.runCommand(cfg).then(function (r) {
      if (!r.ok) { toast((r.errors || ["启动失败"]).join("；")); return; }
      running = true; syncButtons(); clearLogViews();
      $("statusText").textContent = "任务已启动";
      activeTaskId = null; activeTaskEngine = engine === "image" ? engine : "video";
      stopRequested = false;
      rpShowStart(engine);
      toast(estimate ? "内存估算已启动" : "任务已启动");
    }).catch(function (e) { toast("启动异常：" + e); });
  }


  var QUEUE_STATUS_LABELS = {
    queued: "排队中", running: "运行中", paused: "暂停跳过", stopped: "停止",
    succeeded: "完成", failed: "失败"
  };

  function qPrompt(task) {
    var snap = (task && task.snapshot && typeof task.snapshot === "object") ? task.snapshot : {};
    var value = snap.prompt;
    if (value === undefined || value === null || value === "") {
      value = Array.isArray(snap.prompts) ? snap.prompts[0] : snap.prompts;
    }
    var text = String(value || "");
    return text.length > 24 ? text.slice(0, 24) + "…" : text;
  }


  function qName(task) {
    var snap = (task && task.snapshot && typeof task.snapshot === "object") ? task.snapshot : {};
    var raw = snap.output;
    if (raw === undefined || raw === null || raw === "") raw = (task && task.output) || "";
    var text = String(raw || "");
    if (!text.trim()) return "—";


    var cut = Math.max(text.lastIndexOf("\\"), text.lastIndexOf("/"));
    var name = cut >= 0 ? text.slice(cut + 1) : text;
    return name.trim() || "—";
  }

  function qTime(ts) {
    var n = Number(ts || 0);
    if (!n || !isFinite(n)) return "—";
    var d = new Date(n * 1000);
    function pad(v) { return (v < 10 ? "0" : "") + v; }
    return pad(d.getHours()) + ":" + pad(d.getMinutes()) + ":" + pad(d.getSeconds());
  }

  function qButtons(status, task) {
    var defs = {
      queued: [["up", "↑", "上移"], ["down", "↓", "下移"], ["pause", "暂停", "暂停（跳到最后执行）"],
               ["stop", "停止", "停止（需手动开始）"], ["delete", "删除", "删除任务"]],
      paused: [["resume", "开始", "手动开始"], ["stop", "停止", "停止（需手动开始）"], ["delete", "删除", "删除任务"]],
      stopped: [["resume", "开始", "手动开始"], ["delete", "删除", "删除任务"]],
      succeeded: [["delete", "删除", "清理历史"]],


      failed: [["retry", "重试", "用原配置重新入队（保留失败记录）"],
               ["delete", "删除", "清理历史"]]
    };
    var list = (defs[status] || []).slice();
    if (status === "succeeded" && task && taskOutput(task)) {
      list.unshift(["open", "打开输出", "用系统默认程序打开输出"]);
    }
    return list.map(function (item) {
      return '<button class="mini" type="button" data-qact="' + item[0] + '" title="' + item[2]
        + '" aria-label="' + item[2] + '">' + item[1] + "</button>";
    }).join("");
  }

  function renderQueue(list) {
    var box = $("queueList"); if (!box) return;
    var tasks = (list && Array.isArray(list.tasks)) ? list.tasks : [];
    queueTasks = tasks;
    var runningId = list && list.runningId;
    var runningTask = null;
    tasks.forEach(function (task) { if (task.id === runningId) runningTask = task; });

    var runArea = $("queueRunning");
    if (runArea) {
      var runKey = runningTask
        ? ("run|" + String(runningTask.id || "") + "|" + String(runningTask.displayName || "任务"))
        : "empty";
      if (runKey !== queueRunningKey) {
        queueRunningKey = runKey;
        if (runningTask) {
          runArea.innerHTML = '<div class="q-running-head">当前运行中</div>'
            + '<div class="q-running-line"><b>' + esc(runningTask.displayName || "任务")
            + '</b><span class="q-state q-running">运行中</span></div>';
        } else {
          runArea.innerHTML = '<div class="q-running-head">当前运行中</div>'
            + '<div class="q-running-empty" id="queueRunningEmpty">当前没有运行中的队列任务。</div>';
        }
      }
    }

    var waiting = tasks.filter(function (task) { return task.id !== runningId; });
    var qSummary = $("queueSummary");
    if (qSummary) {
      var doneN = tasks.filter(function (t) { return ["succeeded", "failed"].indexOf(String(t.status || "")) >= 0; }).length;
      var activeN = tasks.length - doneN;
      qSummary.textContent = "全部 " + tasks.length + " 个任务 · 进行中 " + activeN + " 个 · 已完成 " + doneN + " 个";
    }
    var empty = $("queueEmpty"); if (empty) empty.hidden = waiting.length > 0;
    var key = waiting.map(function (task) {
      return task.id + "|" + task.status + "|" + task.displayName;
    }).join(",");
    if (key !== queueRowsKey) {
      queueRowsKey = key;
      box.innerHTML = waiting.map(function (task) {
        var status = String(task.status || "queued");
        var prompt = qPrompt(task);
        var name = qName(task);
        var full = (task.snapshot && (task.snapshot.prompt || task.snapshot.prompts)) || prompt;
        return '<div class="q-row" data-task-id="' + esc(task.id) + '" draggable="'
          + (status === "queued" ? "true" : "false") + '">'
          + '<span class="q-seq">' + esc(String(task.seq || "")) + "</span>"
          + '<span class="q-engine">' + esc(task.engine || "video") + "</span>"
          + '<span class="q-name" title="' + esc(name) + '">' + esc(name) + "</span>"
          + '<span class="q-prompt" title="' + esc(String(full)) + '">' + esc(prompt) + "</span>"
          + '<span class="q-state q-' + esc(status) + '">' + esc(QUEUE_STATUS_LABELS[status] || status) + "</span>"
          + '<span class="q-time">' + esc(qTime(task.createdAt)) + "</span>"
          + '<span class="q-ops">' + qButtons(status, task) + "</span></div>";
      }).join("");
    } else {

      Array.prototype.forEach.call(box.querySelectorAll(".q-row"), function (row, index) {
        var task = waiting[index]; if (!task) return;
        var status = String(task.status || "queued");
        var stateEl = row.querySelector(".q-state");
        if (stateEl) {
          stateEl.textContent = QUEUE_STATUS_LABELS[status] || status;
          stateEl.className = "q-state q-" + status;
        }
        row.setAttribute("draggable", status === "queued" ? "true" : "false");
      });
    }
    updateQueueBadge(tasks);
    renderMinQueue(list);
  }

  function updateQueueBadge(tasks) {
    var badge = $("queueBadge"); if (!badge) return;
    var list = tasks || [];
    var count = list.filter(function (task) {
      return ["succeeded", "failed"].indexOf(String(task.status || "")) < 0;
    }).length;
    badge.hidden = count === 0;
    badge.textContent = count > 0 ? String(count) : "";
    badge.title = "未完成任务 " + count;
    var mqBadge = $("minQueueBadge");
    if (mqBadge) {
      mqBadge.hidden = count === 0;
      mqBadge.textContent = count > 0 ? String(count) : "";
      mqBadge.title = "未完成任务 " + count;
    }

    var done = list.filter(function (task) {
      return ["succeeded", "failed"].indexOf(String(task.status || "")) >= 0;
    }).length;
    var set = function (id, value) { var el = $(id); if (el) el.textContent = String(value); };
    set("ctxQueueActive", count);
    set("ctxQueueDone", done);
    set("ctxQueueTotal", list.length);
  }

  function refreshQueue() {
    var a = lazyApi();
    lastQueueRefreshAt = Date.now();
    return a.queueList().then(function (r) {
      var list = (r && r.ok) ? r : null;
      if (list && Object.prototype.hasOwnProperty.call(list, "controller")) {
        queueBackendDriven = list.controller === "backend";
      }
      if (list && typeof list.trayAvailable === "boolean") trayAvailable = list.trayAvailable;
      lastQueueList = list;
      renderQueue(list);
      syncEngineDots(list);
      renderWorksAndStage();
      return list;
    }).catch(function () { return null; });
  }

  function queuePanelVisible() {
    var qd = $("queueDialog"), mq = $("minQueueDialog");
    return !!((qd && qd.open) || (mq && mq.open) || appPage === "queue");
  }

  function maybeRefreshQueue(force) {
    if (force) { refreshQueue(); return; }
    var now = Date.now();
    var interval = queuePanelVisible() ? 150 : 1000;
    if (now - lastQueueRefreshAt < interval) return;
    refreshQueue();
  }

  function queueAct(action, id) {
    var a = lazyApi();
    if (action === "open") {
      var openTask = null;
      for (var oi = 0; oi < queueTasks.length; oi++) {
        if (queueTasks[oi] && queueTasks[oi].id === id) { openTask = queueTasks[oi]; break; }
      }
      if (!openTask) openTask = findTaskById(id);
      if (!openTask) { toast("未找到该任务记录"); return; }
      openOutputPath(taskOutput(openTask), false);
      return;
    }


    if (action === "retry") {
      var source = null;
      for (var i = 0; i < queueTasks.length; i++) {
        if (queueTasks[i] && queueTasks[i].id === id) { source = queueTasks[i]; break; }
      }
      if (!source || !source.snapshot || typeof source.snapshot !== "object"
          || Array.isArray(source.snapshot)) {
        toast("重试失败：未找到该任务的配置快照");
        return;
      }
      var cfg;
      try { cfg = JSON.parse(JSON.stringify(source.snapshot)); }
      catch (error) { toast("重试失败：配置快照无法读取"); return; }
      a.queueEnqueue(cfg).then(function (r) {
        if (!r || !r.ok) {
          toast(((r && r.errors) || ["重试失败"]).join("；"));
          return;
        }
        toast("已重新加入队列");
        uiLog("queue:retry from=" + id + " id=" + String(r.id || "")
          + " engine=" + String(source.engine || "video"));
        refreshQueue();

        if (!queueBackendDriven && !running && !activeTaskId) dispatchIfIdle(null);
      }).catch(function (error) { toast("重试异常：" + String(error)); });
      return;
    }
    var calls = {
      up: ["queueMove", id, -1], down: ["queueMove", id, 1],
      pause: ["queuePause", id], resume: ["queueResume", id],
      stop: ["queueStopTask", id], del: ["queueDelete", id]
    };
    var callArgs = calls[action]; if (!callArgs) return;
    var method = callArgs[0];
    a[method].apply(a, callArgs.slice(1)).then(function (r) {
      if (!r || !r.ok) toast(((r && r.errors) || ["操作失败"]).join("；"));
      uiLog("queue:action action=" + action + " id=" + id);
      refreshQueue();

      if (!queueBackendDriven && action === "resume" && !running && r && r.ok) dispatchIfIdle(null);
    }).catch(function (error) { toast("队列操作异常：" + String(error)); });
  }

  function bindQueue() {
    var dlg = $("queueDialog");
    if ($("queueBtn")) $("queueBtn").onclick = function () {

      if (dlg) { if (!dlg.open) dlg.showModal(); }
      else setPage("queue");
      refreshQueue();
    };
    if ($("closeQueueBtn")) $("closeQueueBtn").onclick = function () { if (dlg) dlg.close(); };
    if ($("queueCloseBtn")) $("queueCloseBtn").onclick = function () { if (dlg) dlg.close(); };
    if ($("queuePageRefreshBtn")) $("queuePageRefreshBtn").onclick = function () {
      refreshQueue().then(function () { toast("队列已刷新"); });
    };
    if (dlg) {
      dlg.addEventListener("cancel", function (e) { e.preventDefault(); dlg.close(); });
      dlg.addEventListener("click", function (e) { if (e.target === dlg) dlg.close(); });
    }
    if ($("clearFinishedBtn")) $("clearFinishedBtn").onclick = function () {
      var a = lazyApi();
      a.queueClearFinished().then(function (r) {
        if (!r || !r.ok) {
          toast(((r && r.errors) || ["清理失败"]).join("；"));
        } else {
          toast("已清理 " + (r.cleared || 0) + " 个历史任务");


          engLast = { video: null, image: null };
          uiLog("queue:clearFinished cleared=" + (r.cleared || 0));
        }
        refreshQueue();
      }).catch(function () {});
    };
    var list = $("queueList"); if (!list) return;

    list.addEventListener("click", function (e) {
      var target = e.target;
      var button = target && target.closest ? target.closest("button[data-qact]") : null;
      if (!button) return;
      var row = button.closest("[data-task-id]"); if (!row) return;
      var act = button.getAttribute("data-qact");
      queueAct(act === "up" || act === "down" ? act : (act === "delete" ? "del" : act),
               row.getAttribute("data-task-id"));
    });
    var dragId = "";
    list.addEventListener("dragstart", function (e) {
      var row = e.target && e.target.closest ? e.target.closest(".q-row") : null;
      if (!row || row.getAttribute("draggable") !== "true") { e.preventDefault(); return; }
      dragId = row.getAttribute("data-task-id");
      if (e.dataTransfer) { e.dataTransfer.setData("text/plain", dragId); e.dataTransfer.effectAllowed = "move"; }
    });
    list.addEventListener("dragover", function (e) {
      var row = e.target && e.target.closest ? e.target.closest(".q-row") : null;
      if (!row || !dragId || row.getAttribute("draggable") !== "true") return;
      e.preventDefault();
      Array.prototype.forEach.call(list.querySelectorAll(".q-row"), function (item) { item.classList.remove("drag-over"); });
      row.classList.add("drag-over");
    });
    list.addEventListener("drop", function (e) {
      var row = e.target && e.target.closest ? e.target.closest(".q-row") : null;
      if (!row || !dragId || row.getAttribute("draggable") !== "true") return;
      e.preventDefault();
      var targetId = row.getAttribute("data-task-id");
      var queued = queueTasks.filter(function (task) { return String(task.status || "") === "queued"; });
      var toIndex = -1;
      for (var i = 0; i < queued.length; i++) { if (queued[i].id === targetId) { toIndex = i; break; } }
      var movingId = dragId; dragId = "";
      row.classList.remove("drag-over");
      if (toIndex < 0 || movingId === targetId) return;
      var a = lazyApi();
      a.queueReorder(movingId, toIndex).then(function (r) {
        if (!r || !r.ok) toast(((r && r.errors) || ["排序失败"]).join("；"));
        uiLog("queue:reorder id=" + movingId + " to=" + toIndex);
        refreshQueue();
      }).catch(function () {});
    });
  }


  function recordEngineResult(engine, result, reason) {
    if (!engine) return;
    var code = (result && result.code !== undefined) ? Number(result.code) : 0;
    engLast[engine] = {
      code: code,
      reason: reason || (code === 0 ? "success" : "failed"),
      ts: Date.now()
    };
  }

  function syncEngineDots(listResult) {
    var tasks = (listResult && Array.isArray(listResult.tasks)) ? listResult.tasks : [];
    var runningId = listResult && listResult.runningId;
    ["video", "image"].forEach(function (engine) {
      var dots = document.querySelectorAll('[data-eng-dot="' + engine + '"]');
      if (!dots.length) return;
      var yellow = (running && activeTaskEngine === engine);
      var red = false;
      tasks.forEach(function (task) {
        if (String(task.engine || "") !== engine) return;
        var status = String(task.status || "");
        if (status === "running" || status === "queued" || status === "paused") yellow = true;
        if (status === "stopped") red = true;
      });
      if (runningId) {
        tasks.forEach(function (task) {
          if (task.id === runningId && String(task.engine || "") === engine) yellow = true;
        });
      }
      var last = engLast[engine];
      if (last && (Number(last.code) !== 0 || last.reason === "stopped" || last.reason === "dispatch_failed")) {
        red = true;
      }
      var cls = "";
      var title = "";
      if (yellow) { cls = "st-run"; title = "有任务进行中（含排队）"; }
      else if (red) { cls = "st-fail"; title = "最近任务失败或中止"; }
      else if (last && Number(last.code) === 0) { cls = "st-done"; title = "最近任务完成"; }
      dots.forEach(function (dot) {
        if (!cls) { dot.hidden = true; dot.className = "ebadge badge dot"; dot.title = ""; return; }
        dot.hidden = false;
        dot.className = "ebadge badge dot " + cls;
        dot.title = title;
      });
    });
  }


  function tryRestoreDispatch() {
    if (restoreDispatchDone) return;
    var a = lazyApi();
    a.queueList().then(function (list) {
      if (!list || !list.ok) return;
      restoreDispatchDone = true;
      if (Object.prototype.hasOwnProperty.call(list, "controller")) {
        queueBackendDriven = list.controller === "backend";
      }
      if (typeof list.trayAvailable === "boolean") trayAvailable = list.trayAvailable;
      lastQueueList = list;
      renderQueue(list);
      var notice = Number(list.resumeNotice || 0);
      if (notice > 0) toast("有 " + notice + " 个任务因程序中断将重新执行");
      syncEngineDots(list);
      renderWorksAndStage();
      var hasQueued = (list.tasks || []).some(function (task) {
        var st = String(task.status || "");
        return st === "queued" || st === "paused";
      });
      if (!queueBackendDriven && hasQueued && !running) dispatchIfIdle(null);
    }).catch(function () {});
  }


  var dispatchBusy = false;
  function dispatchIfIdle(result) {
    if (queueBackendDriven) return Promise.resolve(null);
    if (dispatchBusy) return Promise.resolve(null);
    dispatchBusy = true;
    function release(value) { dispatchBusy = false; return value; }
    var a = lazyApi();
    var code = (result && result.code !== undefined) ? Number(result.code) : 0;
    var reason = stopRequested ? "stopped" : (code === 0 ? "success" : "failed");
    var finishing = activeTaskId
      ? a.queueFinish(activeTaskId, code, reason).catch(function () { return { ok: false }; })
      : Promise.resolve({ ok: true });
    var finishedId = activeTaskId;
    var finishedEngine = activeTaskEngine;
    activeTaskId = null;
    activeTaskEngine = "";
    stopRequested = false;
    return finishing.then(function () {
      if (finishedId) recordEngineResult(finishedEngine, result, reason);
      return a.queueNext();
    }).then(function (next) {
      if (!next || !next.ok || !next.task) {
        running = false; activeTaskId = null; syncButtons();
        refreshQueue();
        return release(null);
      }
      var task = next.task;
      running = true;
      activeTaskId = task.id;
      activeTaskEngine = String(task.engine || "video");
      syncButtons();
      $("statusText").textContent = "队列中任务已启动";
      rpShowStart(activeTaskEngine);
      uiLog("queue:dispatch id=" + task.id + " engine=" + activeTaskEngine);
      refreshQueue();
      function failDispatch(failedId, failedEngine, message) {
        activeTaskId = null; activeTaskEngine = "";
        rpFinish({ code: -1 });
        if (message) toast(message);
        return a.queueFinish(failedId, -1, "dispatch_failed").then(function (res) {
          if (!res || res.ok === false) {
            // 任务已被外部改写或移除：不要误记失败，刷新队列后继续派发下一个。
            running = false; syncButtons(); refreshQueue();
            dispatchBusy = false;
            return dispatchIfIdle(null);
          }
          recordEngineResult(failedEngine, { code: -1 }, "dispatch_failed");
          dispatchBusy = false;
          return dispatchIfIdle(null);
        }).catch(function () {
          running = false; syncButtons(); refreshQueue();
          dispatchBusy = false;
          return release(null);
        });
      }
      return a.runCommand(task.snapshot).then(function (r) {
        if (r && r.ok) return release(r);
        var failedId = task.id;
        var failedEngine = activeTaskEngine;
        var message = "队列任务启动失败：" + ((r && r.errors) || ["派发失败"]).join("；");
        // 心跳过期切换后端接管时，前端可能刚拿到 queueNext 返回；若后端已接管并成功启动同一任务，不要误标失败。
        return a.queueList().then(function (list) {
          if (list && list.ok && list.controller === "backend") {
            var stillTask = null;
            (list.tasks || []).forEach(function (t) {
              if (t && t.id === failedId) stillTask = t;
            });
            var stillStatus = stillTask ? String(stillTask.status || "") : "";
            if (stillTask && stillStatus !== "queued") {
              queueBackendDriven = true;
              if (typeof list.trayAvailable === "boolean") trayAvailable = list.trayAvailable;
              lastQueueList = list;
              renderQueue(list);
              if (stillStatus === "running") {
                running = true; activeTaskId = failedId; activeTaskEngine = failedEngine;
              } else {
                // 后端已经完成该任务（或已推进到下一个）：由后端队列状态接管前端显示。
                running = false; activeTaskId = null; activeTaskEngine = "";
                renderWorksAndStage();
              }
              syncButtons();
              return release({ ok: true });
            }
          }
          return failDispatch(failedId, failedEngine, message);
        }).catch(function () {
          return failDispatch(failedId, failedEngine, message);
        });
      }).catch(function (error) {
        return failDispatch(task.id, activeTaskEngine, "队列派发异常：" + String(error));
      });
    }).catch(function () {
      running = false; activeTaskId = null; activeTaskEngine = ""; syncButtons();
      return release(null);
    });
  }


  var upd = {
    state: null,
    engines: { video: null, image: null },
    tasks: [],
    queue: [], active: false,
    currentEngine: "video"
  };

  function fmtSize(n) {
    var v = Number(n || 0);
    var units = ["B", "KB", "MB", "GB", "TB"];
    var i = 0;
    while (Math.abs(v) >= 1024 && i < units.length - 1) { v /= 1024; i++; }
    return (i === 0 ? v.toFixed(0) : v.toFixed(2)) + " " + units[i];
  }

  function statusLabel(s) {

    s = String(s || "").toLowerCase();
    if (s === "verifying") return "正在校验完整性…";
    if (s === "cancelled") return "已暂停（可续传）";
    if (s === "failed") return "失败（可重试，已保留进度）";
    return ({ queued: "等待中", active: "下载中", succeeded: "已完成",
              failed: "失败", cancelled: "已取消", skipped: "已跳过" })[s] || s || "未知";
  }


  function modelStatusLabel(s) {
    s = String(s || "").toLowerCase();
    if (s === "latest" || s === "installed_local") return "已安装（已是最新）";
    if (s === "outdated") return "已安装（有新版本）";
    if (s === "local_newer") return "已安装（本地更新）";
    if (s === "ignored") return "已跳过此版本";
    if (s === "snoozed") return "已延后提醒";
    if (s === "unknown") return "检查未完成";
    return "未安装";
  }

  function modelIsCurrent(r) {
    var m = (r || {}).models || {};
    return m.status === "latest" || m.status === "installed_local" || m.status === "local_newer";
  }

  function programIsCurrent(p) {
    p = p || {};
    var s = String(p.status || "").toLowerCase();
    return !!(p.exists || p.installedLocal) && (s === "latest" || s === "local_newer" || s === "installed_local");
  }

  function renderBadge() {
    var badge = $("updateBadge"); if (!badge) return;
    var prompts = 0;
    ["video", "image"].forEach(function (e) {
      var b = (upd.engines[e] && upd.engines[e].badge) || {};
      prompts += Number(b.prompt || 0);
    });
    if (!prompts && upd.state && upd.state.badge) {
      prompts = Number(upd.state.badge.prompt || 0);
    }

    var active = upd.tasks.filter(function (t) {

      var s = String(t.status || "").toLowerCase();
      return s === "queued" || s === "active";
    }).length;
    var finished = upd.tasks.filter(function (t) {
      var s = String(t.status || "").toLowerCase();
      return s === "succeeded" || s === "failed" || s === "cancelled";
    }).length;
    if (prompts > 0) {

      badge.hidden = false; badge.className = "badge dot";
      badge.textContent = ""; badge.title = "有更新或缺失项目";
    } else if (active > 0) {

      badge.hidden = false; badge.className = "badge dot-warn";
      badge.textContent = ""; badge.title = "活动下载任务 " + active;
    } else if (finished > 0) {

      badge.hidden = false; badge.className = "badge dot-done";
      badge.textContent = ""; badge.title = "任务已完成，可清除";
    } else {
      badge.hidden = true; badge.textContent = ""; badge.title = "";
    }
  }


  function kindText(t) {
    var label = String(t.label || "");
    var eng = ENGINE_LABELS[t.engine || "video"] || "MiniMax H3 Video";
    var prefix = eng + " · ";
    if (label.indexOf(prefix) === 0) return label.slice(prefix.length);
    if (label) return label;
    return String(t.kind || "任务") + (t.version ? " " + String(t.version).slice(0, 12) : "");
  }

  function renderTasks() {
    var box = $("taskList"); if (!box) return;
    box.innerHTML = "";
    $("taskCount").textContent = String(upd.tasks.length);
    var clearBtn = $("clearTasksBtn");
    if (clearBtn) {
      clearBtn.disabled = !upd.tasks.some(function (t) {
        var s = String(t.status || "").toLowerCase();
        return s === "succeeded" || s === "failed" || s === "cancelled";
      });
    }
    if (!upd.tasks.length) {
      var empty = document.createElement("div");
      empty.className = "list-empty"; empty.textContent = "暂无下载任务";
      box.appendChild(empty); return;
    }
    upd.tasks.forEach(function (t) {

      var taskStatus = String(t.status || "").toLowerCase();
      var card = document.createElement("div"); card.className = "task";


      card.dataset.taskId = String(t.id || "");
      var head = document.createElement("div"); head.className = "row";
      var name = document.createElement("span");
      name.style.flex = "1";
      name.textContent = "[" + (ENGINE_LABELS[t.engine || "video"] || "MiniMax H3 Video")
        + "] " + kindText(t);
      var st = document.createElement("span");
      st.className = "state" + (taskStatus === "succeeded" ? " ok" : (taskStatus === "failed" ? " err" : ""));
      st.textContent = statusLabel(t.status);
      head.appendChild(name); head.appendChild(st);
      var bar = document.createElement("div"); bar.className = "bar";
      var fill = document.createElement("i");
      fill.dataset.role = "task-bar-fill";
      fill.style.width = Math.max(0, Math.min(100, t.percent || 0)) + "%";
      bar.appendChild(fill);
      var foot = document.createElement("div"); foot.className = "row";
      var info = document.createElement("span"); info.className = "hint";
      info.dataset.role = "task-info";
      info.textContent = fmtSize(t.downloaded) + " / " + fmtSize(t.total)
        + (t.speed ? " · " + fmtSize(t.speed) + "/s" : "");
      foot.appendChild(info);
      if (t.error) {
        var err = document.createElement("span"); err.className = "hint"; err.textContent = t.error;
        foot.appendChild(err);
      }
      if (taskStatus === "queued" || taskStatus === "active") {


        var pause = document.createElement("button"); pause.className = "mini primary";
        pause.textContent = "暂停";
        pause.onclick = function () { a_pause(t.id); };
        foot.appendChild(pause);
        foot.appendChild(makeCancelButton(t.id));
      }
      if (taskStatus === "failed" || taskStatus === "cancelled") {

        var retry = document.createElement("button"); retry.className = "mini";
        retry.textContent = taskStatus === "cancelled" ? "继续下载" : "重试";
        retry.onclick = function () { a_retry(t.id); };
        foot.appendChild(retry);
        foot.appendChild(makeCancelButton(t.id));
      }
      card.appendChild(head); card.appendChild(bar); card.appendChild(foot);
      box.appendChild(card);
    });
  }


  function updateTaskProgress(t) {
    var box = $("taskList"); if (!box) return;
    var card = null;
    for (var i = 0; i < box.children.length; i++) {
      var el = box.children[i];
      if (el.dataset && el.dataset.taskId === String(t.id || "")) { card = el; break; }
    }
    if (!card) { renderTasks(); return; }
    var fill = card.querySelector('[data-role="task-bar-fill"]');
    var info = card.querySelector('[data-role="task-info"]');
    if (!fill || !info) { renderTasks(); return; }
    fill.style.width = Math.max(0, Math.min(100, Number(t.percent) || 0)) + "%";
    info.textContent = fmtSize(t.downloaded) + " / " + fmtSize(t.total)
      + (t.speed ? " · " + fmtSize(t.speed) + "/s" : "");
  }


  function a_pause(id) {
    var a = api(); if (!a) return;
    a.pauseDownload(id).then(function (r) {
      toast(r.ok ? "已暂停任务，可在任务列表继续下载"
        : (r.errors || ["暂停失败"]).join("；"));
      loadAllEngines();
    }).catch(function (err) { toast("暂停失败：" + String(err)); });
  }


  function makeCancelButton(id) {
    var cancel = document.createElement("button"); cancel.className = "mini danger";
    cancel.textContent = "取消";
    cancel.onclick = function () { a_delete(id); };
    return cancel;
  }


  function a_delete(id) {
    confirmDialog({
      title: "取消下载任务",
      body: "将彻底删除该任务及其已下载的临时文件（.part），此操作不可恢复。确定继续？",
      okText: "确定取消", cancelText: "返回",
      danger: true, cancelDefault: true,
      token: "__delete_task_" + id + "__"
    }).then(function (result) {
      if (!result || result.stale || !result.accepted) return;
      var a = api(); if (!a) return;
      return a.deleteDownloadTask(id).then(function (r) {
        toast(r.ok ? ("已取消任务，删除 " + Number(r.parts_removed || 0) + " 个临时文件")
          : (r.errors || ["取消失败"]).join("；"));
        loadAllEngines();
      });
    }).catch(function (err) { toast("取消失败：" + String(err)); });
  }

  function a_retry(id) {
    var a = api(); if (!a) return;
    a.retryDownload(id).then(function (r) {
      toast(r.ok ? "任务已重新入队" : (r.errors || ["重试失败"]).join("；"));
      loadAllEngines();
    });
  }


  function a_clearFinished() {
    var a = api(); if (!a) return;
    a.clearFinishedDownloads().then(function (r) {
      if (!r || !r.ok) {
        toast(((r && r.errors) || ["清除失败"]).join("；"));
        return;
      }
      toast("已清除 " + Number(r.cleared || 0) + " 个已完成任务");
      return loadAllEngines();
    }).catch(function (err) { toast("清除失败：" + String(err)); });
  }

  function applyCheckState(p) {
    if (!upd.state) upd.state = {};
    if (p.program && Object.keys(p.program).length) upd.state.program = p.program;
    if (p.models && Object.keys(p.models).length) upd.state.models = p.models;
    if (typeof p.offline === "boolean") upd.state.offline = p.offline;
    if (p.checkedAt) upd.state.lastCheck = p.checkedAt;
    if (typeof p.checking === "boolean") upd.state.checking = p.checking;

    var keys = Object.keys(p.engines || {});
    if (keys.length === 1) refreshEngineUpdate(keys[0]);
    else loadAllEngines();
  }


  function applyGlobalSettings() {
    var source = "modelscope";
    var sourceSet = false;
    var settings = null;
    var anyOffline = false;
    var anyChecking = false;
    var lastCheck = 0;
    ["video", "image"].forEach(function (e) {
      var r = upd.engines[e] || {};


      if (r.source && !sourceSet) { source = r.source; sourceSet = true; }
      if (!settings && r.settings) settings = r.settings;
      if (r.offline) anyOffline = true;
      if (r.checking) anyChecking = true;
      if (Number(r.lastCheck || 0) > lastCheck) lastCheck = Number(r.lastCheck);
    });
    var src = $("updateSource"); if (src) src.value = source;
    var s = settings || {};
    var concurrentSel = $("dlConcurrentSelect");
    if (concurrentSel) {
      var rawLimit = (s.maxConcurrent !== undefined && s.maxConcurrent !== null)
        ? s.maxConcurrent : (upd.settings && upd.settings.maxConcurrent);
      var limit = Math.max(1, Math.min(4, Number(rawLimit || 2)));
      concurrentSel.value = String(limit);
    }
    var verify = $("verifySha256"); if (verify) verify.checked = s.verifySha256 !== false;
    var policy = s.keepOldVersions || "all";
    ["keepOldAll", "keepOldOne", "keepOldNone"].forEach(function (id) {
      var el = $(id); if (el) el.checked = el.value === policy;
    });
    var checkedLabel = lastCheck ? new Date(lastCheck * 1000).toLocaleString() : "—";
    var status = $("updateStatus");
    if (status) {
      status.textContent = anyChecking ? "检查中…"
        : (anyOffline ? "检查未完成（离线）"
          : (lastCheck ? "上次检查 " + checkedLabel : "尚未检查"));
    }
    var info = $("lastCheckInfo");
    if (info) info.textContent = "上次检查：" + checkedLabel + " · 离线降级：" + (anyOffline ? "是" : "否");
  }


  var GH_MIRROR_RE = /^https?:\/\/[A-Za-z0-9.-]+(:\d+)?\/$/;
  function validateMirrorInput() {
    var input = $("ghMirrorUrl"), hint = $("ghMirrorHint"), toggle = $("ghMirrorEnabled");
    var apply = $("ghMirrorApplyBtn");
    if (!input || !hint) return false;
    var raw = input.value;
    if (!raw.trim()) {
      hint.style.color = "";
      hint.textContent = "尚未设置镜像地址；填写合法地址后点「确认」保存，直接点「确认」则关闭镜像并清除旧配置。";
      if (apply) apply.disabled = false;
      if (toggle) toggle.disabled = false;
      return false;
    }
    if (!GH_MIRROR_RE.test(raw)) {
      hint.style.color = "#ff8a8a";
      hint.textContent = "地址格式不正确：须为 http(s)://域名[:端口]/（以单个 / 结尾，不含路径/查询），例如 https://gh.linkease.net:5443/";
      if (apply) apply.disabled = true;
      if (toggle) toggle.disabled = false;
      return false;
    }
    hint.style.color = "";
    hint.textContent = "格式正确：点「确认」后仅 GitHub 程序包下载经该镜像，模型下载与检查接口不受影响。";
    if (apply) apply.disabled = false;
    if (toggle) toggle.disabled = false;
    return true;
  }
  function applyMirrorSettings(cfg) {
    cfg = cfg || {};
    var input = $("ghMirrorUrl"), toggle = $("ghMirrorEnabled"), mode = $("ghMirrorMode");
    if (input) input.value = String(cfg.url || "");
    if (mode) mode.value = (cfg.mode === "concat") ? "concat" : "replace";
    if (toggle) toggle.checked = !!cfg.enabled;
    validateMirrorInput();
  }
  function loadGithubMirror() {
    var a = api();
    if (!a || typeof a.getGithubMirror !== "function") return Promise.resolve(null);
    return a.getGithubMirror().then(function (r) {
      if (r && r.ok) applyMirrorSettings(r.githubMirror || r);
      return r;
    }).catch(function () { return null; });
  }
  function saveGithubMirror() {
    var a = api();
    if (!a || typeof a.setGithubMirror !== "function") return Promise.resolve(null);
    var input = $("ghMirrorUrl"), toggle = $("ghMirrorEnabled"), mode = $("ghMirrorMode");
    var url = input ? input.value : "";
    var enabled = !!(toggle && toggle.checked);
    var chosen = mode ? mode.value : "replace";

    if (url && !validateMirrorInput()) return Promise.resolve(null);
    if (!url) enabled = false;
    return a.setGithubMirror(enabled, url, chosen).then(function (r) {
      if (r && r.ok) {
        toast(r.githubMirror && r.githubMirror.enabled
          ? "已确认并启用 GitHub 加速镜像" : "已确认 GitHub 镜像设置");
      } else {
        toast(((r && r.errors) || ["保存失败"]).join("；"));
        validateMirrorInput();
      }
      return r;
    }).catch(function (e) { toast("保存镜像设置失败：" + String(e)); return null; });
  }


  function applyVideoState(r) {
    r = r || {};
    var p = r.program || {};
    var prog = $("progInfo");
    if (prog) {
      prog.innerHTML = "程序：<b>" + esc(p.local || "未知") + "</b> / 远端 <b>"
        + esc(p.remote || "—") + "</b> · " + esc(statusLabel(p.status))
        + (p.note ? " · " + esc(p.note) : "");
    }
    var list = r.workflows || [];
    $("wfT2va").checked = list.indexOf("t2va") >= 0;
    $("wfFl2va").checked = list.indexOf("fl2va") >= 0;
    $("wfRef2va").checked = list.indexOf("ref2va") >= 0;
    $("wfVideoRef").checked = !!r.videoRef;
    $("wfVideoRef").disabled = !$("wfRef2va").checked && !r.full;
    $("wfFull").checked = !!r.full;
    var modelStatus = $("modelStatusText");
    if (modelStatus) modelStatus.textContent = "模型：" + modelStatusLabel(r.models && r.models.status);

    var current = modelIsCurrent(r);
    $("estimateText").textContent = "预估下载：" + (current ? "0 B" : (r.estimateLabel || "—"));
    $("spaceText").textContent = "可用空间：" + fmtSize(r.freeBytes || 0);
    var modelBtn = $("downloadModelsBtn");
    if (modelBtn) {
      modelBtn.disabled = current;
      modelBtn.textContent = current ? "已安装（已是最新）" : "下载所选模型";
    }
    applyProgramButton("video", r);
  }


  function loadAllEngines() {
    var a = api(); if (!a) return Promise.resolve();
    var keys = ["video", "image"];
    return Promise.all(keys.map(function (e) {
      return a.getEngineState(e).catch(function () { return null; });
    })).then(function (results) {
      keys.forEach(function (e, i) {
        var r = results[i];
        if (r && r.ok) upd.engines[e] = r;
      });
      renderAllEngineCards();
      applyGlobalSettings();
      mergeGlobalTasks();
      renderTasks();
      renderBadge();
    });
  }

  function renderAllEngineCards() {
    applyVideoState(upd.engines.video || {});
    ["image"].forEach(function (e) {
      renderEngineCard(e, upd.engines[e] || {});
    });
  }


  function refreshUpdate() { return loadAllEngines(); }


  function refreshEngineUpdate(engine) {
    var a = api(); if (!a) return Promise.resolve();
    var key = engine || "video";
    return a.getEngineState(key).then(function (r) {
      if (!r || !r.ok) return;
      upd.engines[key] = r;
      if (key === "video") applyVideoState(r);
      else renderEngineCard(key, r);
      applyGlobalSettings();
      mergeGlobalTasks();
      renderTasks();
      renderBadge();
    }).catch(function (err) { toast("刷新状态失败：" + String(err)); });
  }


  function preserveLiveProgress(snapshot, previous) {
    if (!previous) return snapshot;
    var copy = Object.assign({}, snapshot);
    copy.status = String(copy.status || "").toLowerCase();

    if (typeof copy.speed !== "number" && typeof previous.speed === "number") {
      copy.speed = previous.speed;
    }
    var live = copy.status === "active" || copy.status === "queued" || copy.status === "verifying";
    if (!live) return copy;
    var fresh = typeof previous.progressAt === "number"
      && (Date.now() - previous.progressAt) <= 2000;
    if (fresh) {
      copy.downloaded = previous.downloaded;
      copy.percent = previous.percent;
      copy.speed = previous.speed;
    } else {
      var snap = Number(copy.downloaded || 0);
      var mem = Number(previous.downloaded || 0);
      if (snap < mem && snap >= mem * 0.9) {
        copy.downloaded = mem;
        copy.percent = Math.max(Number(copy.percent || 0), Number(previous.percent || 0));
        copy.speed = previous.speed;
      }
    }
    if (typeof previous.progressAt === "number") copy.progressAt = previous.progressAt;
    return copy;
  }


  function mergeGlobalTasks() {
    var out = [];
    ["video", "image"].forEach(function (e) {
      var list = (upd.engines[e] && upd.engines[e].tasks) || [];
      list.forEach(function (t) {
        var copy = Object.assign({}, t);
        if (!copy.engine) copy.engine = e;
        var previous = null;
        upd.tasks.forEach(function (x) { if (x.id === copy.id) previous = x; });


        copy = preserveLiveProgress(copy, previous);
        out.push(copy);
      });
    });
    upd.tasks = out;
  }


  function checkEngine(engine) {
    var a = api(); if (!a) return;
    a.checkNowEngine(engine).then(function (r) {
      toast(r.ok ? ("正在检查 " + (ENGINE_LABELS[engine] || engine))
        : (r.errors || ["检查失败"]).join("；"));
      return refreshEngineUpdate(engine);
    }).catch(function (err) { toast("检查异常：" + String(err)); });
  }


  function checkAllEngines() {
    var a = api(); if (!a) return;
    var chain = Promise.resolve();
    var failed = [];
    ["video", "image"].forEach(function (e) {
      chain = chain.then(function () {
        return a.checkNowEngine(e).then(function (r) {
          if (!r || !r.ok) failed.push((r && r.errors || ["检查失败"]).join("；"));
        }).catch(function (err) { failed.push(String(err)); });
      });
    });
    chain.then(function () {
      toast(failed.length ? ("检查未完成：" + failed.join("；")) : "两个引擎检查完成");
      return loadAllEngines();
    });
  }


  function setGlobalSource(value) {
    var a = api(); if (!a) return;
    Promise.all(["video", "image"].map(function (e) {
      return a.setSourceEngine(value, e);
    })).then(function (results) {
      var bad = results.filter(function (r) { return !r || !r.ok; });
      toast(bad.length ? "部分引擎切换下载源失败" : "已切换下载源，两个引擎均已生效");
      return loadAllEngines();
    }).catch(function (err) { toast("切换下载源失败：" + String(err)); });
  }


  var ENGINE_LABELS = {"video": "MiniMax H3 Video", "image": "MiniMax H3 Image"};

  var PROGRAM_BTN_IDS = {
    video: "engVideoProgramBtn", image: "engImageProgramBtn"
  };
  function applyProgramButton(engine, r) {
    var btn = $(PROGRAM_BTN_IDS[engine]); if (!btn) return;
    var p = (r || {}).program || {};


    var current = programIsCurrent(p);
    var ready = !!(p.remote && p.url) && !current;
    btn.disabled = !ready;
    btn.textContent = current ? "已安装（已是最新）" : "下载程序更新";
    btn.title = current
      ? "当前引擎程序已就绪：" + (p.exe || "同目录")
      : (ready
         ? ("下载 " + (ENGINE_LABELS[engine] || engine) + " 程序 " + p.remote)
         : "暂无远端版本，请先检查更新");
  }


  function downloadEngineProgram(engine) {
    var a = api(); if (!a) return;
    var state = upd.engines[engine] || {};
    var p = state.program || {};
    if (programIsCurrent(p)) { toast("程序已安装且已是最新，无需重复下载"); return; }
    var remote = p.remote || "";
    if (!remote || !p.url) { toast("请先检查更新"); return; }
    var label = ENGINE_LABELS[engine] || engine;
    confirmDialog({
      title: "确认下载 · " + label,
      body: "将下载 " + label + " 程序 " + remote
        + (p.sizeLabel ? "（约 " + p.sizeLabel + "）" : "") + "，确定继续？",
      okText: "确定下载", cancelText: "取消", danger: true,
      cancelDefault: true, token: "__eng_" + engine + "_prog_dl__"
    }).then(function (result) {
      if (!result || result.stale || !result.accepted) return;


      return a.enqueueDownloadEngine(engine, "program", remote, []).then(function (r) {
        toast(r && r.ok ? "程序下载任务已加入队列"
          : ((r && r.errors) || ["无法开始下载"]).join("；"));
        return loadAllEngines();
      });
    }).catch(function (err) { toast("程序下载失败：" + String(err)); });
  }

  var GROUP_LABELS = {
    base: "基础（约 87.04 GiB）", online_conditioning: "在线条件（+26.11 GiB）"
  };


  function engineIds(engine) {
    return {prog: "engImageProgInfo", check: "engImageCheckBtn", ver: "engImageManualVersion",
            setVer: "engImageSetManualBtn", groups: "engImageGroupsBox", est: "engImageEstimate",
            modelStatus: "engImageModelStatus", space: "engImageSpace", dl: "engImageDownloadBtn"};
  }

  function selectedEngineGroups(engine) {
    var box = $(engineIds(engine).groups); if (!box) return [];
    return Array.prototype.slice.call(box.querySelectorAll("input[type=checkbox]"))
      .filter(function (el) { return el.checked; }).map(function (el) { return el.value; });
  }


  function renderGroupsBox(engine, r) {
    var box = $(engineIds(engine).groups); if (!box) return;
    box.innerHTML = "";
    var selected = r.selectedGroups || [];
    (r.groups || []).forEach(function (g) {
      var label = document.createElement("label"); label.className = "wf";
      var cb = document.createElement("input"); cb.type = "checkbox"; cb.value = g;
      cb.checked = selected.indexOf(g) >= 0;
      var size = (r.groupSizes || {})[g] || 0;
      cb.onchange = function () { updateEngineEstimate(engine); };
      label.appendChild(cb);
      label.appendChild(document.createTextNode(
        " " + (GROUP_LABELS[g] || g) + (size ? " · " + fmtSize(size) : "")));
      box.appendChild(label);
    });
  }


  function renderEngineCard(engine, r) {
    if (engine !== "image") return;
    r = r || {};
    var ids = engineIds(engine);
    var p = r.program || {};
    var prog = $(ids.prog);
    if (prog) {
      prog.innerHTML = "程序：<b>" + esc(p.local || "未知") + "</b> / 远端 <b>"
        + esc(p.remote || "—") + "</b> · " + esc(statusLabel(p.status))
        + (p.note ? " · " + esc(p.note) : "");
    }
    applyProgramButton(engine, r);
    renderGroupsBox(engine, r);
    var ms = $(ids.modelStatus);
    if (ms) ms.textContent = "模型：" + modelStatusLabel(r.models && r.models.status);

    var current = modelIsCurrent(r);
    var est = $(ids.est);
    if (est) est.textContent = "本次预计下载：" + (current ? "0 B" : (r.estimateLabel || "—"));
    var selectedCount = (r.selectedGroups || []).length;
    var enough = Number(r.freeBytes || 0) >= Number(r.estimateBytes || 0) * 1.05;
    var space = $(ids.space);
    if (space) {
      space.textContent = "可用空间：" + fmtSize(r.freeBytes || 0)
        + (enough || current ? "" : "（不足，需约 " + (r.estimateLabel || "—") + "）");
    }
    var btn = $(ids.dl);
    if (btn) {
      btn.disabled = current || selectedCount === 0 || !enough;
      btn.textContent = current ? "已安装（已是最新）" : "下载所选档位";
    }
  }


  function updateEngineEstimate(engine) {
    var a = api(); if (!a) return;
    var groups = selectedEngineGroups(engine);
    var ids = engineIds(engine);
    a.setSelectedGroups(engine, groups).then(function (r) {
      if (!r || !r.ok) { toast((r && r.errors || ["保存档位失败"]).join("；")); return; }
      return a.getEngineState(engine).then(function (s) {
        if (!s || !s.ok) return;
        upd.engines[engine] = s;
        var ms = $(ids.modelStatus);
        if (ms) ms.textContent = "模型：" + modelStatusLabel(s.models && s.models.status);
        var current = modelIsCurrent(s);
        var est = $(ids.est);
        if (est) est.textContent = "本次预计下载：" + (current ? "0 B" : (s.estimateLabel || "—"));
        var enough = Number(s.freeBytes || 0) >= Number(s.estimateBytes || 0) * 1.05;
        var btn = $(ids.dl);
        if (btn) {
          btn.disabled = current || groups.length === 0 || !enough;
          btn.textContent = current ? "已安装（已是最新）" : "下载所选档位";
        }
        var space = $(ids.space);
        if (space) {
          space.textContent = "可用空间：" + fmtSize(s.freeBytes || 0)
            + (enough || current ? "" : "（不足，需约 " + (s.estimateLabel || "—") + "）");
        }
        mergeGlobalTasks(); renderTasks(); renderBadge();
      });
    }).catch(function (err) { toast("体积估算失败：" + String(err)); });
  }


  function downloadEngineModels(engine) {
    var a = api(); if (!a) return;
    var groups = selectedEngineGroups(engine);
    if (!groups.length) { toast("请先选择至少一个模型档位"); return; }
    a.getEngineState(engine).then(function (s) {
      if (modelIsCurrent(s)) { toast("模型已安装且已是最新，无需重复下载"); return null; }
      var label = (s && s.estimateLabel) ? s.estimateLabel : "所选档位";
      return confirmDialog({
        title: "确认下载 · " + (ENGINE_LABELS[engine] || engine),
        body: "将下载 " + (ENGINE_LABELS[engine] || engine) + " 模型「" + groups.join("、")
          + "」约 " + label + "，确定继续？",
        okText: "确定下载", cancelText: "取消", danger: true,
        cancelDefault: true, token: "__eng_" + engine + "_dl__"
      }).then(function (result) {
        if (!result || result.stale || !result.accepted) return;
        return a.enqueueDownloadEngine(engine, "model", "", groups).then(function (r) {
          toast(r.ok ? ("下载任务已加入队列，约 " + (r.label || "")) : (r.errors || ["无法开始下载"]).join("；"));
          return loadAllEngines();
        });
      });
    }).catch(function (err) { toast("下载失败：" + String(err)); });
  }

  function syncWorkflows() {
    if ($("wfRef2va").checked) $("wfFl2va").checked = true;
    if ($("wfFl2va").checked || $("wfRef2va").checked) $("wfT2va").checked = true;
    $("wfVideoRef").disabled = !$("wfRef2va").checked && !$("wfFull").checked;
    var a = api(); if (!a) return;
    var ids = ["wfT2va", "wfFl2va", "wfRef2va"];
    var keys = ["t2va", "fl2va", "ref2va"];
    var list = [];
    ids.forEach(function (id, i) { if ($(id).checked) list.push(keys[i]); });
    a.setWorkflows(list, $("wfVideoRef").checked, $("wfFull").checked).then(function (r) {
      if (r && r.ok) $("estimateText").textContent = "预估下载：" + r.estimateLabel;
    }).catch(function () {});
  }

  function showNextPrompt() {
    if (upd.active || $("promptDialog").open || !upd.queue.length) return;
    var p = upd.queue.shift();
    upd.active = true;

    var rendered = (p.options || []).map(function (o) { return o.action || "?"; }).join("|");
    uiLog("prompt:show id=" + String(p.id || "") + " object=" + String(p.object || "")
      + " options=" + rendered + " queue=" + upd.queue.length);
    $("promptTitle").textContent = p.title || "更新提示";
    $("promptBody").textContent = p.body || "";
    var box = $("promptOptions"); box.innerHTML = "";
    (p.options || []).forEach(function (opt) {
      var b = document.createElement("button");
      b.type = "button";
      b.textContent = opt.label || opt.action || "确定";
      b.setAttribute("data-action", opt.action || "");
      if (opt.primary) b.className = "primary";
      b.onclick = function () { answerPrompt(p, opt); };
      box.appendChild(b);
    });
    $("promptDialog").showModal();
  }


  var FALLBACK_ENGINES = ["video", "image"];
  var FALLBACK_KINDS = ["program", "model", "models"];

  function fallbackTarget(prompt) {
    var promptId = String((prompt && prompt.id) || "");
    var objectKind = String((prompt && prompt.object) || "");
    if (!objectKind) {

      var parts = promptId.split("-");
      var scenario = parts[parts.length - 1] || "";
      var base = parts.length >= 2 ? parts[parts.length - 2] : "";
      var prefix = parts.length >= 3 ? parts[parts.length - 3] : "";
      if ((scenario === "missing" || scenario === "outdated") && base) {
        objectKind = prefix ? prefix + "-" + base : base;
      } else {
        objectKind = promptId;
      }
    }
    var engine = "";
    var kind = objectKind;
    var cut = objectKind.lastIndexOf("-");
    if (cut > 0) {
      var candidate = objectKind.slice(0, cut);
      var suffix = objectKind.slice(cut + 1);
      if (FALLBACK_ENGINES.indexOf(candidate) >= 0 && FALLBACK_KINDS.indexOf(suffix) >= 0) {
        engine = candidate;
        kind = suffix;
      }
    }
    return { object: objectKind, engine: engine, kind: kind };
  }

  function fallbackEnqueue(p, opt) {
    var a = api(); if (!a) return Promise.resolve(null);
    var target = fallbackTarget(p);
    var version = String((p && p.remote) || "");
    uiLog("prompt:fallback object=" + target.object + " engine=" + target.engine
      + " kind=" + target.kind + " version=" + version);


    if (target.engine && target.engine !== "video") {
      var groups = [];
      if (target.kind !== "program" && a.getEngineState) {
        return a.getEngineState(target.engine).then(function (s) {
          groups = (s && s.selectedGroups) || [];
          return a.enqueueDownloadEngine(target.engine, target.kind, version, groups);
        }).catch(function () {

          return a.enqueueDownloadEngine(target.engine, target.kind, version, []);
        });
      }
      return a.enqueueDownloadEngine(target.engine, target.kind, version, groups);
    }
    return a.enqueueDownload(target.kind, version);
  }


  var fallbackAttempted = {};
  function tryFallback(p, opt, reason) {
    var key = String((p && p.id) || "") + "|" + String((opt && opt.action) || "");
    var detail = String(reason || "");
    if (fallbackAttempted[key]) {
      uiLog("prompt:fallback:skip reason=already_attempted key=" + key);
      return Promise.resolve(null);
    }
    if (/missing required key|invalid args|unknown argument|unexpected argument/i.test(detail)) {
      uiLog("prompt:fallback:skip reason=arg_shape_error detail=" + detail);
      return Promise.resolve(null);
    }
    fallbackAttempted[key] = true;
    uiLog("prompt:fallback:trigger reason=" + detail);
    return fallbackEnqueue(p, opt);
  }

  function answerPrompt(p, opt) {
    var a = api();
    var action = String((opt && opt.action) || "");
    var promptId = String((p && p.id) || "");
    uiLog("prompt:click id=" + promptId + " action=" + action
      + " object=" + String((p && p.object) || "")
      + " bridge=" + (a ? "ready" : "null"));
    if (!a) { toast("后台服务尚未就绪，请稍候重试"); return; }
    $("promptDialog").close();
    upd.active = false;
    var payload = {

      object: p.object || "", version: p.remote || "", url: p.url || p.page || "",

      engine: p.engine || "", page: p.page || "", id: promptId
    };
    a.resolvePrompt(promptId, action, payload).then(function (r) {
      uiLog("prompt:result id=" + promptId + " action=" + action
        + " ok=" + !!(r && r.ok) + " next=" + String((r && r.next) || "")
        + " errors=" + String(((r && r.errors) || []).join("|")));
      if (!r || !r.ok) {
        toast(((r && r.errors) || ["操作失败"]).join("；"));

        if (action === "download" || action === "downloadAll") {
          return tryFallback(p, opt, "command_returned_not_ok").then(function (fallback) {
            uiLog("prompt:fallback:result ok=" + !!(fallback && fallback.ok));
            if (fallback && fallback.ok) toast("下载任务已加入队列");
            refreshUpdate();
            setTimeout(showNextPrompt, 120);
          }).catch(function (e) {
            uiLog("prompt:fallback:error " + String(e));
            setTimeout(showNextPrompt, 120);
          });
        }
      } else if (r.next === "location") {
        locationFlow(String(p.object || (p.id && p.id.indexOf("program-") >= 0 ? "program" : "model")));
      } else if (r.next === "download" || r.next === "downloadAll") {
        toast("下载任务已加入队列");
      } else if (r.next === "switch_source") {
        toast("已切回国内源，正在重新检查");
      } else if (r.next === "browser") {
        toast(r.url ? "已尝试用系统浏览器打开下载页" : "已处理");
      } else if (r.next === "retry") {
        toast("正在重新检查更新");
        if (typeof checkAllEngines === "function") checkAllEngines();
      } else if (r.next === "snoozed") {
        toast("已延后提醒");
      } else if (r.next === "ignored") {
        toast("已跳过此版本");
      }
      refreshUpdate();
      setTimeout(showNextPrompt, 120);
    }).catch(function (e) {
      uiLog("prompt:error id=" + promptId + " action=" + action + " error=" + String(e));
      toast("操作异常：" + e);
      if (action === "download" || action === "downloadAll") {
        tryFallback(p, opt, "command_error " + String(e)).then(function () {
          refreshUpdate(); setTimeout(showNextPrompt, 120);
        }).catch(function () { setTimeout(showNextPrompt, 120); });
      } else {
        setTimeout(showNextPrompt, 120);
      }
    });
  }

  function locationFlow(kind) {
    var a = api(); if (!a) return;
    chooseLocationJS(kind).then(function (r) {
      if (!r || !r.ok) return null;
      return a.confirmLocation(kind, r.path, false).then(function (c) {
        if (c && !c.ok && c.needForce) {
          var msg = (c.warnings || ["目录可能不完整"]).join("；") + "。仍要继续吗？";
          return confirmDialog({
            title: "目录可能不完整", body: msg,
            okText: "仍要继续", cancelText: "取消",
            danger: true, defaultCancel: true, token: "__location__"
          }).then(function (result) {
            if (!result || result.stale || !result.accepted) return null;
            return a.confirmLocation(kind, r.path, true).then(finishLocation);
          });
        }
        return finishLocation(c);
      });
    }).catch(function (e) { toast("指定位置失败：" + e); });
  }
  function finishLocation(c) {
    if (!c || !c.ok) {
      toast(((c && c.errors) || ["校验失败"]).join("；")); return;
    }
    toast("已保存位置" + (c.version ? "（" + String(c.version).slice(0, 12) + "）" : ""));
    refreshUpdate();
  }

  function applyWindowState(payload) {
    var button = $("winMaxBtn"); if (!button) return;
    var maximized = !!(payload && payload.maximized);
    button.dataset.maximized = maximized ? "true" : "false";
    button.textContent = maximized ? "▣" : "□";
    var label = maximized ? "还原" : "最大化";
    button.setAttribute("aria-label", label); button.title = label;
  }


  var lastProgressApplyLog = 0;

  function pollUpdate() {
    var a = api(); if (!a) return;
    a.pollUpdateEvents().then(function (r) {
      if (!r || !r.ok) return;
      (r.events || []).forEach(function (ev) {
        var p = ev.payload || {};
        if (ev.kind === "check_state") {
          applyCheckState(p);
        } else if (ev.kind === "prompt") {
          upd.queue.push(p);
        } else if (ev.kind === "progress") {
          var t = null;
          upd.tasks.forEach(function (x) { if (x.id === p.id) t = x; });
          if (t) {
            t.downloaded = p.downloaded; t.total = p.total;
            t.percent = p.percent; t.speed = p.speed;

            t.progressAt = Date.now();

            updateTaskProgress(t);
            var applyNow = Date.now();
            if (applyNow - lastProgressApplyLog >= 1000) {
              lastProgressApplyLog = applyNow;
              uiLog("event:apply kind=progress id=" + String(p.id || "")
                + " downloaded=" + (Number(p.downloaded) || 0)
                + " percent=" + (Number(p.percent) || 0));
            }
          }
        } else if (ev.kind === "task_state") {
          var next = p.task || {};
          if (p.status === "verifying") next.status = "verifying";
          var found = false;
          upd.tasks.forEach(function (x, i) {
            if (x.id === next.id) {

              upd.tasks[i] = preserveLiveProgress(next, x);
              found = true;
            }
          });
          if (!found) upd.tasks.push(next);
          renderTasks(); renderBadge();

          var doneKind = String(next.kind || "").toLowerCase();
          if (String(p.status || "").toLowerCase() === "succeeded") {
            var doneEngine = String(next.engine || p.engine || "video");
            uiLog("cli:download:succeeded engine=" + doneEngine + " kind=" + doneKind
              + " id=" + String(next.id || ""));
            if (doneKind === "program") {
              refreshCliInfo(doneEngine);
              if (vulkanRetry) vulkanRetry(doneEngine);
            } else if (doneKind === "models" || doneKind === "model") {


              refreshEngineUpdate(doneEngine);
            }
          }
        } else if (ev.kind === "toast" && p.message) {
          toast(p.message);
        } else if (ev.kind === "ui_command" && p.cmd === "close_confirm") {
          openCloseConfirm(p.token, p.tray_available !== false);
        } else if (ev.kind === "ui_command" && p.cmd === "dismiss_confirm") {
          dismissConfirm(p.token);
        } else if (ev.kind === "window_transparency") {
          applyWindowBackdropState(p.mode, p.applied, p.supported);
        } else if (ev.kind === "window_state") {
          applyWindowState(p);
        }
      });
      showNextPrompt();
    }).catch(function () {});
  }


  var UI_SHELL_KEY = "h3-ui-shell";
  var UI_RAIL_KEY = "h3-rail-collapsed";
  var UI_PAGE_IDS = ["generate", "works", "queue", "skills", "models", "logs", "settings"];
  var appPage = "generate";
  function readUiPref(key) {
    try { return localStorage.getItem(key); } catch (e) { return null; }
  }
  function writeUiPref(key, value) {
    try { localStorage.setItem(key, value); } catch (e) {  }
  }
  function getShell() {
    return document.documentElement.getAttribute("data-shell") === "workbench" ? "workbench" : "minimal";
  }
  function syncShellButtons(shell) {
    var seg = $("shellSeg"); if (!seg) return;
    seg.querySelectorAll("button[data-shell]").forEach(function (b) {
      var on = b.getAttribute("data-shell") === shell;
      b.setAttribute("aria-checked", on ? "true" : "false");
      b.classList.toggle("active", on);
    });
  }
  function setShell(shell, persist, keepPage) {
    var want = shell === "workbench" ? "workbench" : "minimal";
    document.documentElement.setAttribute("data-shell", want);
    if (persist) writeUiPref(UI_SHELL_KEY, want);
    syncShellButtons(want);

    if (want === "minimal" && !keepPage && appPage !== "generate" && appPage !== "settings") {
      setPage("generate");
    }
    syncHwLoop();
  }
  function setRail(collapsed, persist) {
    var root = document.documentElement;
    root.setAttribute("data-rail", collapsed ? "collapsed" : "expanded");
    var btn = $("railCollapseBtn");
    if (btn) {
      btn.setAttribute("aria-expanded", collapsed ? "false" : "true");
      var label = collapsed ? "展开侧栏" : "折叠侧栏";
      btn.title = label;
      btn.setAttribute("aria-label", label);
    }
    if (persist) writeUiPref(UI_RAIL_KEY, collapsed ? "1" : "0");
  }
  function syncMinNavPageState(page) {
    document.querySelectorAll("#minNav [data-nav-go]").forEach(function (b) {
      var on = b.getAttribute("data-nav-go") === page;
      b.classList.toggle("active", on);
      if (on) b.setAttribute("aria-current", "page"); else b.removeAttribute("aria-current");
    });
  }
  function setPage(page) {
    if (UI_PAGE_IDS.indexOf(page) < 0) page = "generate";
    if (getShell() === "minimal" && page !== "generate" && page !== "settings") {
      setShell("workbench", true, true);
    }
    appPage = page;
    document.documentElement.setAttribute("data-page", page);
    document.querySelectorAll(".app-page").forEach(function (p) {
      p.hidden = p.getAttribute("data-page") !== page;
    });
    document.querySelectorAll(".nav-item[data-nav]").forEach(function (b) {
      var on = b.getAttribute("data-nav") === page;
      b.classList.toggle("active", on);
      if (on) b.setAttribute("aria-current", "page"); else b.removeAttribute("aria-current");
    });
    document.querySelectorAll(".ctx-panel").forEach(function (panel) {
      panel.classList.toggle("active", panel.getAttribute("data-ctx-panel") === page);
    });
    syncMinNavPageState(page);
    var sc = $("appScroll"); if (sc) sc.scrollTop = 0;
    if (page === "queue") { try { refreshQueue(); } catch (e) {} }
    if (page === "works") { try { refreshQueue(); renderWorksAndStage(); refreshLoraScan(); refreshSkills(); } catch (e) {} }
    if (page === "skills") { try { refreshSkills(); } catch (e) {} }
    if (page === "models") {
      try { loadAllEngines(); loadGithubMirror(); } catch (e) {}
    }
  }
  function ctxJumpTo(selector) {
    var target = document.querySelector(selector); if (!target) return;
    var sc = $("appScroll"); if (!sc) return;
    var sticky = document.querySelector(".settings-head");
    var stickyH = (appPage === "settings" && sticky) ? sticky.getBoundingClientRect().height : 0;
    var top = target.getBoundingClientRect().top - sc.getBoundingClientRect().top + sc.scrollTop - stickyH - 14;
    var reduce = !!(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
    sc.scrollTo({ top: Math.max(0, top), behavior: reduce ? "auto" : "smooth" });
    target.classList.remove("ctx-flash");
    void target.offsetWidth;
    target.classList.add("ctx-flash");
    setTimeout(function () { target.classList.remove("ctx-flash"); }, 1300);
  }
  function bindRadioNav(group, attr, onSelect) {
    if (!group) return;
    group.addEventListener("keydown", function (e) {
      var keys = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"];
      if (keys.indexOf(e.key) < 0) return;
      var btns = Array.prototype.slice.call(group.querySelectorAll("[role=radio]"));
      if (!btns.length) return;
      var cur = btns.indexOf(document.activeElement);
      if (cur < 0) {
        cur = btns.findIndex(function (b) { return b.getAttribute("aria-checked") === "true"; });
      }
      if (cur < 0) cur = 0;
      var next = cur;
      if (e.key === "ArrowRight" || e.key === "ArrowDown") next = (cur + 1) % btns.length;
      else if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = (cur + btns.length - 1) % btns.length;
      else if (e.key === "Home") next = 0;
      else if (e.key === "End") next = btns.length - 1;
      e.preventDefault();
      try { btns[next].focus(); } catch (err) {}
      var val = btns[next].getAttribute(attr);
      if (val) onSelect(val);
    });
  }
  function bindShellUi() {
    var shellSeg = $("shellSeg");
    if (shellSeg) {
      shellSeg.querySelectorAll("button[data-shell]").forEach(function (b) {
        b.onclick = function () { setShell(b.getAttribute("data-shell"), true); };
      });
      bindRadioNav(shellSeg, "data-shell", function (v) { setShell(v, true); });
    }
    document.querySelectorAll("#minNav .min-task").forEach(function (b) {
      b.onclick = function () {
        setEngine(b.getAttribute("data-min-engine"));
        setPage("generate");
      };
    });
    if ($("minAllTasksBtn")) $("minAllTasksBtn").onclick = function () {
      setShell("workbench", true, true);
      setPage("generate");
    };
    document.querySelectorAll("[data-nav-go]").forEach(function (b) {
      b.onclick = function () { setPage(b.getAttribute("data-nav-go")); };
    });
    if ($("sideStatus")) $("sideStatus").onclick = function () { setPage("settings"); };
    if ($("railCollapseBtn")) $("railCollapseBtn").onclick = function () {
      setRail(document.documentElement.getAttribute("data-rail") !== "collapsed", true);
    };
    if ($("navGenerate")) $("navGenerate").onclick = function () { setPage("generate"); };
    if ($("settingsBackBtn")) $("settingsBackBtn").onclick = function () { setPage("generate"); };
    document.querySelectorAll(".ctx-link[data-jump]").forEach(function (b) {
      b.onclick = function () { ctxJumpTo(b.getAttribute("data-jump")); };
    });
    bindWorkbenchV380();
    setShell(getShell(), false, true);
    var savedRail = readUiPref(UI_RAIL_KEY);
    var collapsed = savedRail === "1" || (savedRail == null && window.innerWidth <= 900);
    setRail(collapsed, savedRail != null);
    setPage("generate");
  }


  var TASK_INTROS = {
    "video:t2va": ["文生视频（T2VA）", "文生视频（T2VA）：只需写一段画面与声音提示词，由 MiniMax H3 Video 直接生成视频。"],
    "video:fl2va": ["首尾帧（FL2VA）", "首尾帧（FL2VA）：给定关键帧序列与可选最终帧，生成连续过渡视频；支持多段与逐段提示词。"],
    "video:ref2va": ["多模态参考（REF2VA）", "多模态参考（REF2VA）：结合图片 / 视频 / 音频参考生成视频；在提示词中用 <Picture 1> / <Video 1> / <Audio 1> 引用。"],
    "image:t2i": ["文生图（T2I）", "文生图（T2I）：输入提示词生成图像，支持批量输出与 32 对齐宽高。"],
    "image:edit": ["图像编辑（EDIT）", "图像编辑（EDIT）：上传参考图并按提示词修改，未手动指定尺寸时跟随参考图原图分辨率。"]
  };
  var worksFilter = "all";
  var worksQuery = "";
  var worksRenderKey = "";
  var recentWorksKey = "";

  var workFavs = {};
  var workFavOnly = false;
  var WORK_FAV_KEY = "h3-work-favs";
  try {
    var wfSaved = JSON.parse(readUiPref(WORK_FAV_KEY) || "[]");
    if (Array.isArray(wfSaved)) wfSaved.forEach(function (id) { if (id) workFavs[String(id)] = 1; });
  } catch (e) { workFavs = {}; }
  function saveWorkFavs() { writeUiPref(WORK_FAV_KEY, JSON.stringify(Object.keys(workFavs))); }
  var stagePaths = { video: "", image: "" };
  var hwTimer = null;
  var HW_DOCK_KEY = "h3-hw-collapsed";
  var assetTab = "works";
  var ASSET_TAB_KEY = "h3-asset-tab";
  var assetsKey = "";
  var assetPromptsCache = [];
  var minQueueKey = "";

  function clearLogViews() {
    var box = $("logArea"); if (box) box.textContent = "";
    ["wsLogArea", "imgWsLogArea"].forEach(function (id) { var el = $(id); if (el) el.textContent = ""; });
    var lc = $("ctxLogCount"); if (lc) lc.textContent = "0";
  }
  function currentTaskKey() {
    if (currentEngine === "image") return "image:" + (imageState.mode === "edit" ? "edit" : "t2i");
    return "video:" + (["t2va", "fl2va", "ref2va"].indexOf(state.mode) >= 0 ? state.mode : "t2va");
  }
  function updateTaskIntro() {
    var key = currentTaskKey();
    var info = TASK_INTROS[key] || TASK_INTROS["video:t2va"];
    var title = $("taskIntroTitle"), desc = $("taskIntroDesc");
    if (title) title.textContent = info[0];
    if (desc) desc.textContent = info[1];
  }
  function syncTaskCtxUi() {
    var key = currentTaskKey();
    document.querySelectorAll("#ctxTaskList [data-ctx-task]").forEach(function (b) {
      var on = b.getAttribute("data-ctx-task") === key;
      b.classList.toggle("active", on);
      b.setAttribute("aria-pressed", on ? "true" : "false");
    });
  }
  function selectTask(key) {
    var parts = String(key || "").split(":");
    var engine = parts[0] === "image" ? "image" : "video";
    var mode = parts[1] || (engine === "image" ? "t2i" : "t2va");
    setEngine(engine);
    if (engine === "image") {
      if (mode === "edit" || mode === "t2i") imageState.mode = mode;
      renderImageAll();
    } else {
      if (["t2va", "fl2va", "ref2va"].indexOf(mode) >= 0) state.mode = mode;
      normalize(); renderAll();
    }
    setPage("generate");
    updateTaskIntro();
    syncTaskCtxUi();
  }

  function taskEngineOf(task) {
    var snap = (task && task.snapshot && typeof task.snapshot === "object") ? task.snapshot : {};
    return (task && task.engine === "image") || snap.engine === "image" ? "image" : "video";
  }
  function taskOutput(task) {
    var snap = (task && task.snapshot && typeof task.snapshot === "object") ? task.snapshot : {};
    var raw = snap.output;
    if (raw === undefined || raw === null || raw === "") raw = (task && task.output) || "";
    return String(raw || "").trim();
  }
  function workPromptText(task, maxLen) {
    var snap = (task && task.snapshot && typeof task.snapshot === "object") ? task.snapshot : {};
    var value = snap.prompt;
    if (value === undefined || value === null || value === "") {
      value = Array.isArray(snap.prompts) ? snap.prompts[0] : snap.prompts;
    }
    var text = String(value || "").replace(/\s+/g, " ").trim();
    var limit = maxLen || 72;
    return text.length > limit ? text.slice(0, limit) + "…" : text;
  }
  function workMeta(task) {
    var snap = (task && task.snapshot && typeof task.snapshot === "object") ? task.snapshot : {};
    var engine = taskEngineOf(task);
    var modeLabels = { t2va: "T2VA", fl2va: "FL2VA", ref2va: "Ref2VA", t2i: "T2I", edit: "EDIT" };
    var mode = String(snap.mode || (engine === "image" ? "t2i" : "t2va")).toLowerCase();
    var bits = [engine === "image" ? "图像" : "视频", modeLabels[mode] || mode.toUpperCase()];
    if (snap.size) bits.push(String(snap.size).replace(",", " × "));
    if (engine === "video") {
      var f = Number(snap.frames);
      if (isFinite(f) && f > 0) bits.push(f + " 帧");
    } else {
      var steps = Number(snap.steps);
      if (isFinite(steps) && steps > 0) bits.push(steps + " 步");
    }
    if (task && task.createdAt) bits.push(qTime(task.createdAt));
    return bits.join(" · ");
  }
  function collectWorks() {
    var list = (lastQueueList && Array.isArray(lastQueueList.tasks)) ? lastQueueList.tasks : [];
    var out = [];
    list.forEach(function (task) {
      if (!task || String(task.status || "") !== "succeeded") return;
      if (!taskOutput(task)) return;
      out.push(task);
    });
    out.sort(function (a, b) { return Number(b.createdAt || 0) - Number(a.createdAt || 0); });
    return out;
  }
  function workById(id) {
    var works = collectWorks();
    for (var i = 0; i < works.length; i++) if (String(works[i].id) === String(id)) return works[i];
    return null;
  }
  function openOutputPath(path, reveal) {
    var raw = String(path || "").trim();
    if (!raw) { toast("暂无可打开的输出"); return; }
    var a = lazyApi();
    if (typeof a.openOutput !== "function") { toast("当前版本不支持打开输出"); return; }
    a.openOutput(raw, !!reveal).then(function (r) {
      if (!r || !r.ok) toast(((r && r.errors) || ["打开失败"]).join("；"));
    }).catch(function (e) { toast("打开失败：" + String(e)); });
  }
  function loadTaskSnapshot(task) {
    if (!task || !task.snapshot || typeof task.snapshot !== "object") {
      toast("未找到该任务的参数快照");
      return;
    }
    var snap;
    try { snap = clone(task.snapshot); } catch (e) { toast("参数快照无法读取"); return; }
    var engine = taskEngineOf(task);
    if (engine === "image") {
      delete snap.engine;
      imageState = Object.assign(clone(IMAGE_DEFAULT), snap);
      if (!Array.isArray(imageState.images)) imageState.images = [];
      if (imageState.mode !== "edit") imageState.mode = "t2i";
      stateByEngine.image = imageState;
      setEngine("image");
      renderImageAll();
    } else {
      state = mergeLoadedConfig(snap);
      normalize();
      stateByEngine.video = state;
      setEngine("video");
      renderAll();
    }
    setPage("generate");
    updateTaskIntro();
    syncTaskCtxUi();
    toast("已载入参数快照");
  }
  function workIconSvg(engine) {
    if (engine === "image") {
      return '<svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="8.5" cy="9.5" r="1.5"/><path d="m21 15-5-5L5 20"/></svg>';
    }
    return '<svg viewBox="0 0 24 24" width="22" height="22" fill="currentColor" aria-hidden="true"><path d="M8 5v14l11-7z"/></svg>';
  }
  function workOpsHtml(task, compact) {
    var id = esc(String(task.id || ""));
    return '<button class="mini" type="button" data-work-act="load" data-work-id="' + id + '" title="把该任务的参数快照载入创作台">载入参数</button>'
      + '<button class="mini" type="button" data-work-act="open" data-work-id="' + id + '" title="用系统默认程序打开输出">' + (compact ? "打开" : "打开输出") + "</button>"
      + (compact ? "" : '<button class="mini" type="button" data-work-act="reveal" data-work-id="' + id + '" title="在资源管理器中定位输出">所在目录</button>');
  }
  function recentWorkHtml(task) {
    var engine = taskEngineOf(task);
    var name = qName(task);
    return '<div class="recent-work" data-work-id="' + esc(String(task.id || "")) + '">'
      + '<span class="recent-work-thumb" data-engine="' + engine + '" aria-hidden="true">' + workIconSvg(engine) + "</span>"
      + '<div class="recent-work-info"><div class="recent-work-name" title="' + esc(name) + '">' + esc(name)
      + '</div><div class="recent-work-meta" title="' + esc(workMeta(task)) + '">' + esc(workMeta(task)) + "</div></div>"
      + '<div class="recent-work-ops">' + workOpsHtml(task, true) + "</div></div>";
  }
  function renderStageWidget(engine) {
    var ids = engine === "image" ? {
      preview: "imgStagePreview", title: "imgStageTitle", hint: "imgStageHint", meta: "imgStageMeta",
      open: "imgStageOpenBtn", reveal: "imgStageRevealBtn"
    } : {
      preview: "stagePreview", title: "stageTitle", hint: "stageHint", meta: "stageMeta",
      open: "stageOpenBtn", reveal: "stageRevealBtn"
    };
    var preview = $(ids.preview); if (!preview) return;
    var works = collectWorks().filter(function (task) { return taskEngineOf(task) === engine; });
    var first = works[0] || null;
    var path = first ? taskOutput(first) : "";
    stagePaths[engine] = path;
    preview.setAttribute("data-state", first ? "ready" : "empty");
    var title = $(ids.title), hint = $(ids.hint), meta = $(ids.meta);
    if (title) title.textContent = first ? qName(first) : "暂无输出作品";
    if (hint) hint.textContent = first
      ? (workPromptText(first, 96) || "生成完成，可打开输出或在作品页查看。")
      : "生成完成后会在这里显示最近输出的文件与快捷操作。";
    if (meta) meta.textContent = first ? (workMeta(first) + (path ? " · " + path : "")) : "";
    [ids.open, ids.reveal].forEach(function (id) {
      var btn = $(id); if (btn) btn.disabled = !first || !path;
    });
  }
  function renderRecentWorks() {
    var works = collectWorks();
    var key = works.slice(0, 5).map(function (t) {
      return [t.id, taskOutput(t), taskEngineOf(t), workMeta(t), workPromptText(t, 24)].join("|");
    }).join("||");
    if (key === recentWorksKey) return;
    recentWorksKey = key;
    var html = works.length
      ? works.slice(0, 4).map(recentWorkHtml).join("")
      : '<div class="list-empty">暂无成功作品。完成生成后会自动出现在这里。</div>';
    ["recentWorksList", "imgRecentWorksList"].forEach(function (id) {
      var box = $(id); if (box) box.innerHTML = html;
    });
  }
  function workCardHtml(task) {
    var engine = taskEngineOf(task);
    var name = qName(task);
    var prompt = workPromptText(task, 120);
    var id = String(task.id || "");
    var fav = !!workFavs[id];
    return '<article class="work-card" data-work-id="' + esc(id) + '">'
      + '<div class="work-thumb" data-engine="' + engine + '"><span class="work-thumb-ico" aria-hidden="true">' + workIconSvg(engine) + "</span>"
      + '<span class="work-engine-tag">' + (engine === "image" ? "图像" : "视频") + "</span>"
      + '<button class="work-star' + (fav ? " on" : "") + '" type="button" data-work-act="fav" data-work-id="' + esc(id) + '" title="收藏 / 取消收藏" aria-label="收藏作品" aria-pressed="' + (fav ? "true" : "false") + '">★</button></div>'
      + '<div class="work-name" title="' + esc(name) + '">' + esc(name) + "</div>"
      + '<div class="work-meta">' + esc(workMeta(task)) + "</div>"
      + (prompt ? '<div class="work-prompt" title="' + esc(prompt) + '">' + esc(prompt) + "</div>" : "")
      + '<div class="work-ops">' + workOpsHtml(task, false)
      + '<button class="mini danger" type="button" data-work-act="del-record" data-work-id="' + esc(id) + '" title="删除该任务历史记录（不删除已输出文件）">删除记录</button>'
      + "</div></article>";
  }
  function renderWorks() {
    var works = collectWorks();
    var counts = {
      all: works.length,
      video: works.filter(function (t) { return taskEngineOf(t) === "video"; }).length,
      image: works.filter(function (t) { return taskEngineOf(t) === "image"; }).length
    };
    var setCount = function (id, v) { var el = $(id); if (el) el.textContent = String(v); };
    setCount("ctxWorksAllCount", counts.all);
    setCount("ctxWorksVideoCount", counts.video);
    setCount("ctxWorksImageCount", counts.image);
    document.querySelectorAll("[data-work-filter]").forEach(function (b) {
      var on = b.getAttribute("data-work-filter") === worksFilter;
      b.classList.toggle("active", on);
      b.setAttribute("aria-pressed", on ? "true" : "false");
    });
    var favBox = $("worksFavOnly");
    if (favBox && favBox.checked !== !!workFavOnly) favBox.checked = !!workFavOnly;
    var query = String(worksQuery || "").trim().toLowerCase();
    var visible = works.filter(function (task) {
      if (worksFilter !== "all" && taskEngineOf(task) !== worksFilter) return false;
      if (workFavOnly && !workFavs[String(task.id || "")]) return false;
      if (!query) return true;
      var hay = (qName(task) + " " + workPromptText(task, 400)).toLowerCase();
      return hay.indexOf(query) >= 0;
    });
    var key = worksFilter + "|" + query + "|" + (workFavOnly ? "fav" : "") + "|" + Object.keys(workFavs).sort().join(",") + "|" + works.map(function (t) {
      return [t.id, taskOutput(t), t.status, workMeta(t), workPromptText(t, 80)].join(":");
    }).join("||");
    var countEl = $("worksCount");
    if (countEl) countEl.textContent = visible.length + " 个作品";
    if (key === worksRenderKey) return;
    worksRenderKey = key;
    var grid = $("worksGrid"), empty = $("worksEmpty");
    if (grid) grid.innerHTML = visible.map(workCardHtml).join("");
    if (empty) empty.hidden = visible.length > 0;
  }
  function renderWorksAndStage() {
    renderStageWidget("video");
    renderStageWidget("image");
    renderRecentWorks();
    renderWorks();
    renderAssets();
  }
  function setWorksFilter(filter) {
    worksFilter = (filter === "video" || filter === "image") ? filter : "all";
    worksRenderKey = "";
    renderWorks();
  }


  function taskListNewest() {
    var list = (lastQueueList && Array.isArray(lastQueueList.tasks)) ? lastQueueList.tasks.slice() : [];
    list.sort(function (a, b) { return Number((b && b.createdAt) || 0) - Number((a && a.createdAt) || 0); });
    return list;
  }


  var ASSET_LIB_KEY = "h3-asset-library";
  var REF_CAT_LABEL = { character: "角色", scene: "场景", prop: "道具", other: "其他" };
  var REF_CAT_ORDER = ["character", "scene", "prop", "other"];
  var assetLibrary = { refs: [], prompts: [] };
  var assetRefSel = {};
  var assetPromptSel = {};
  var assetRefAll = [], assetRefView = [], assetPromptAll = [], assetPromptView = [];
  var refThumbCache = {};
  function normAssetPath(p) { return String(p || "").trim().replace(/\//g, "\\").toLowerCase(); }
  function refMediaType(kind) {
    var k = String(kind || "");
    if (k === "image" || k === "参考图" || k === "关键帧" || k === "尾帧") return "image";
    if (k === "video" || k === "参考视频") return "video";
    if (k === "audio" || k === "参考音频") return "audio";
    return "other";
  }
  function refKindFromExt(path) {
    var ext = (String(path || "").match(/\.([a-z0-9]+)$/i) || ["", ""])[1].toLowerCase();
    if (["png", "jpg", "jpeg", "webp", "bmp", "gif"].indexOf(ext) >= 0) return "参考图";
    if (["mp4", "mov", "webm", "mkv", "avi"].indexOf(ext) >= 0) return "参考视频";
    if (["wav", "mp3", "flac", "m4a", "ogg"].indexOf(ext) >= 0) return "参考音频";
    return "";
  }
  function loadAssetLibrary() {
    try {
      var raw = JSON.parse(readUiPref(ASSET_LIB_KEY) || "{}");
      var refs = (raw && Array.isArray(raw.refs)) ? raw.refs : [];
      var prompts = (raw && Array.isArray(raw.prompts)) ? raw.prompts : [];
      assetLibrary = {
        refs: refs.filter(function (r) { return r && r.path; }).map(function (r) {
          var path = String(r.path);
          var kind = String(r.kind || "参考图");
          var cat = REF_CAT_LABEL.hasOwnProperty(r.category) ? String(r.category) : "other";
          var created = Number(r.createdAt || r.addedAt || 0);
          return {
            id: String(r.id || ""), name: String(r.name || pathBaseName(path) || path), path: path, kind: kind,
            category: cat, note: String(r.note || ""), source: String(r.source || "current"),
            createdAt: created, addedAt: Number(r.addedAt || created)
          };
        }),
        prompts: prompts.filter(function (p) { return p && p.text; }).map(function (p) {
          return { id: String(p.id || ""), title: String(p.title || ""), text: String(p.text), engine: String(p.engine || "video"), mode: String(p.mode || ""), createdAt: Number(p.createdAt || 0) };
        })
      };
    } catch (e) { assetLibrary = { refs: [], prompts: [] }; }
  }
  function saveAssetLibrary() {
    try { writeUiPref(ASSET_LIB_KEY, JSON.stringify(assetLibrary)); } catch (e) {  }
  }
  function assetLibUid(prefix) {
    return prefix + "-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 7);
  }
  loadAssetLibrary();
  function collectAssetRefs() {
    var refs = [], seen = {};
    (assetLibrary.refs || []).forEach(function (r) {
      var p = String(r.path || "").trim();
      if (!p) return;
      var kind = String(r.kind || "参考图");
      var key = kind + "|" + normAssetPath(p);
      if (seen[key]) return;
      seen[key] = 1;
      var created = Number(r.createdAt || r.addedAt || 0);
      refs.push({
        id: String(r.id || ""), saved: true, path: p, kind: kind, taskId: "",
        name: String(r.name || pathBaseName(p) || p), category: REF_CAT_LABEL.hasOwnProperty(r.category) ? r.category : "other",
        note: String(r.note || ""), source: String(r.source || "current"),
        meta: (r.source === "import" ? "已导入" : "收藏") + " · " + (created ? qTime(created) : "资产库")
      });
    });
    taskListNewest().forEach(function (task) {
      if (!task || !task.snapshot || typeof task.snapshot !== "object") return;
      var snap = task.snapshot, engine = taskEngineOf(task);
      var metaBase = (engine === "image" ? "图像" : "视频") + " · " + qName(task) + " · " + qTime(task.createdAt);
      function add(path, kind) {
        var p = String(path || "").trim();
        if (!p) return;
        var key = kind + "|" + normAssetPath(p);
        if (seen[key]) return;
        seen[key] = 1;
        refs.push({
          saved: false, path: p, kind: kind, taskId: String(task.id || ""), meta: metaBase,
          name: pathBaseName(p) || p, category: "other", note: ""
        });
      }
      function addArr(arr, kind) {
        if (!Array.isArray(arr)) return;
        arr.forEach(function (item) {
          if (typeof item === "string") add(item, kind);
          else if (item && typeof item === "object") add(item.path, kind);
        });
      }
      addArr(snap.images, "参考图");
      addArr(snap.refImages, "参考图");
      addArr(snap.keyframes, "关键帧");
      add(snap.lastImage, "尾帧");
      addArr(snap.refVideos, "参考视频");
      addArr(snap.refAudios, "参考音频");
      add(snap.commonRefAudio, "参考音频");
      addArr(snap.loras, "LoRA");
    });
    return refs;
  }
  function collectAssetPrompts() {
    var out = [], seen = {};
    (assetLibrary.prompts || []).forEach(function (p) {
      var text = String(p.text || "").trim();
      if (!text) return;
      var key = "saved|" + text;
      if (seen[key]) return;
      seen[key] = 1;
      var metaParts = ["已保存"];
      if (p.engine) metaParts.push(p.engine === "image" ? "图像" : "视频");
      if (p.mode) metaParts.push(p.mode);
      if (p.createdAt) metaParts.push(qTime(p.createdAt));
      out.push({
        saved: true, savedId: String(p.id || ""), title: String(p.title || ""), text: text,
        taskId: "", task: null, engine: String(p.engine || "video"), mode: String(p.mode || ""),
        meta: metaParts.join(" · ")
      });
    });
    taskListNewest().forEach(function (task) {
      if (!task || !task.snapshot || typeof task.snapshot !== "object") return;
      var snap = task.snapshot, engine = taskEngineOf(task);
      var values = [];
      if (snap.prompt !== undefined && snap.prompt !== null && String(snap.prompt).trim()) values.push(String(snap.prompt));
      if (Array.isArray(snap.prompts)) {
        snap.prompts.forEach(function (p) { if (p !== undefined && p !== null && String(p).trim()) values.push(String(p)); });
      }
      values.forEach(function (text) {
        var key = String(task.id || "") + "|" + text;
        if (seen[key]) return;
        seen[key] = 1;
        out.push({
          saved: false, text: text, taskId: String(task.id || ""), task: task,
          engine: engine, mode: String(snap.mode || ""), meta: workMeta(task)
        });
      });
    });
    return out;
  }
  function collectAssetRecipes() {
    var out = [];
    taskListNewest().forEach(function (task) {
      if (!task || String(task.status || "") !== "succeeded") return;
      if (!task.snapshot || typeof task.snapshot !== "object") return;
      out.push(task);
    });
    return out;
  }
  function assetRefCardHtml(ref, index) {
    var id = esc(ref.taskId), path = esc(ref.path), savedId = esc(ref.id || "");
    var media = refMediaType(ref.kind);
    var ops = '<button class="mini" type="button" data-asset-act="use-ref" data-asset-kind="' + esc(ref.kind || "") + '" data-asset-path="' + path + '" title="加入当前创作台生成">加入生成</button>';
    if (!ref.saved && ref.taskId) ops += '<button class="mini" type="button" data-asset-act="load" data-work-id="' + id + '">载入任务参数</button>';
    ops += '<button class="mini" type="button" data-asset-act="open-file" data-asset-path="' + path + '" title="用系统默认程序打开素材">打开</button>';
    ops += '<button class="mini" type="button" data-asset-act="reveal" data-asset-path="' + path + '">所在目录</button>';
    if (ref.saved) ops += '<button class="mini danger" type="button" data-asset-act="remove-ref" data-asset-id="' + savedId + '">移除</button>';
    var check = ref.saved
      ? '<label class="asset-check" title="选择此素材"><input type="checkbox" data-ref-check="' + savedId + '"' + (assetRefSel[String(ref.id)] ? " checked" : "") + ' aria-label="选择参考素材 ' + esc(ref.name || ref.kind) + '"></label>'
      : "";
    var thumb = media === "image"
      ? '<div class="asset-ref-thumb" data-ref-thumb="' + index + '"><span>IMG</span></div>'
      : '<div class="asset-ref-thumb is-kind" aria-hidden="true"><span>' + (media === "video" ? "▶" : (media === "audio" ? "♪" : "◇")) + "</span></div>";
    var fields = "";
    if (ref.saved) {
      var cat = ref.category || "other";
      var catOpts = REF_CAT_ORDER.map(function (c) {
        return '<option value="' + c + '"' + (cat === c ? " selected" : "") + ">" + REF_CAT_LABEL[c] + "</option>";
      }).join("");
      fields = '<div class="asset-ref-fields"><select class="mini" data-ref-cat="' + savedId + '" aria-label="参考素材分类">' + catOpts + "</select>"
        + '<input class="mini" type="text" data-ref-note="' + savedId + '" value="' + esc(ref.note || "") + '" placeholder="备注（可选）" aria-label="参考素材备注"></div>';
    }
    return '<article class="asset-ref-card' + (ref.saved ? " is-saved" : "") + (assetRefSel[String(ref.id)] ? " is-selected" : "") + '" data-ref-id="' + savedId + '">'
      + check + thumb
      + '<div class="asset-ref-info"><div class="asset-ref-head"><span class="asset-ref-badge" data-kind="' + esc(ref.kind) + '">' + esc(ref.kind) + "</span>"
      + '<span class="asset-ref-name" title="' + path + '">' + esc(ref.name || pathBaseName(ref.path)) + "</span></div>"
      + '<div class="asset-ref-path" title="' + path + '">' + path + "</div>"
      + '<div class="asset-ref-meta">' + esc(ref.meta) + (ref.saved ? " · " + REF_CAT_LABEL[ref.category || "other"] : "") + "</div>"
      + fields
      + '<div class="asset-ref-ops">' + ops + "</div></div></article>";
  }
  function assetPromptCardHtml(item, index) {
    var id = esc(item.taskId), savedId = esc(item.savedId || "");
    var ops = '<button class="mini" type="button" data-asset-act="copy-prompt" data-asset-index="' + index + '">复制</button>'
      + '<button class="mini" type="button" data-asset-act="use-prompt" data-asset-index="' + index + '">填入提示词</button>';
    if (!item.saved && item.taskId) ops += '<button class="mini" type="button" data-asset-act="load" data-work-id="' + id + '">载入参数</button>';
    if (item.saved) ops += '<button class="mini danger" type="button" data-asset-act="remove-prompt" data-asset-id="' + savedId + '">删除</button>';
    var check = item.saved
      ? '<label class="asset-check" title="选择此提示词"><input type="checkbox" data-prompt-check="' + savedId + '"' + (assetPromptSel[String(item.savedId)] ? " checked" : "") + ' aria-label="选择提示词"></label>'
      : "";
    return '<article class="asset-prompt-card' + (item.saved ? " is-saved" : "") + (item.saved && assetPromptSel[String(item.savedId)] ? " is-selected" : "") + '">'
      + '<div class="asset-prompt-text">' + esc(item.text) + "</div>"
      + '<div class="asset-item-meta">' + check + '<span class="hint">' + esc(item.meta) + "</span>"
      + '<div class="asset-item-ops">' + ops + "</div></div></article>";
  }
  function assetRecipeCardHtml(task) {
    var id = esc(String(task.id || "")), name = qName(task), prompt = workPromptText(task, 120);
    return '<article class="asset-recipe-card"><div class="work-name">' + esc(name) + "</div>"
      + '<div class="work-meta">' + esc(workMeta(task)) + "</div>"
      + (prompt ? '<div class="work-prompt">' + esc(prompt) + "</div>" : "")
      + '<div class="asset-item-ops" style="margin-top:8px"><button class="mini" type="button" data-asset-act="load" data-work-id="' + id + '">载入参数</button>'
      + '<button class="mini" type="button" data-asset-act="open" data-work-id="' + id + '">打开输出</button></div></article>';
  }
  function copyTextToClipboard(text, okMsg) {
    var value = String(text || "");
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(value).then(function () { toast(okMsg || "已复制"); }).catch(fallback);
    } else fallback();
    function fallback() {
      var ta = document.createElement("textarea");
      ta.value = value; ta.style.position = "fixed"; ta.style.left = "-9999px";
      document.body.appendChild(ta); ta.select();
      try { document.execCommand("copy"); toast(okMsg || "已复制"); }
      catch (e) { toast("复制失败，请手动选择"); }
      ta.remove();
    }
  }
  function loadAssetModels() {
    var a = lazyApi(); if (!a || typeof a.getEngineState !== "function") return;
    ["video", "image"].forEach(function (engine) {
      var el = $(engine === "video" ? "assetModelVideoMeta" : "assetModelImageMeta");
      if (el) el.textContent = "状态加载中…";
      a.getEngineState(engine).then(function (r) {
        if (!el) return;
        if (!r || !r.ok) { el.textContent = "状态不可用，前往模型管理查看。"; return; }
        var prog = (r.program && (r.program.local || r.program.remote)) || "—";
        var model = modelStatusLabel(r.models && r.models.status);
        var src = r.source === "modelscope" ? "ModelScope" : (r.source === "huggingface" ? "HuggingFace" : (r.source || "—"));
        el.textContent = "CLI 版本：" + prog + " · 模型：" + model + " · 源：" + src;
      }).catch(function () { if (el) el.textContent = "状态不可用，前往模型管理查看。"; });
    });
  }
  function updateAssetModelCount() {
    var el = $("ctxModelsCount");
    if (el) el.textContent = String(2 + (loraFiles || []).length + (skills || []).length);
  }
  function renderAssetLoras() {
    var box = $("assetLoraList"), empty = $("assetLoraEmpty");
    if (!box) return;
    var list = loraFiles || [];
    if (empty) empty.hidden = list.length > 0;
    box.innerHTML = list.map(function (f, i) {
      var p = String(f.path || "");
      var label = f.folder ? (f.folder + "/" + f.name) : String(f.name || "");
      var already = (state.loras || []).some(function (l) { return String(l.path || "").toLowerCase() === p.toLowerCase(); });
      return '<div class="asset-list-row"><span class="name" title="' + esc(p) + '">' + esc(label) + '</span><span class="meta">' + esc(fmtSize(f.sizeBytes || 0)) + "</span>"
        + '<button class="mini" type="button" data-asset-act="use-lora" data-asset-index="' + i + '"' + (already ? " disabled" : "") + ">" + (already ? "已添加" : "加入视频 LoRA") + "</button></div>";
    }).join("");
  }
  function renderAssetSkills() {
    var box = $("assetSkillList"), empty = $("assetSkillEmpty");
    if (!box) return;
    var list = skills || [];
    if (empty) empty.hidden = list.length > 0;
    box.innerHTML = list.map(function (s, i) {
      var meta = (s.source === "builtin" ? "内置示例" : "用户技能") + (s.version ? " · v" + s.version : "") + (s.description ? " · " + s.description : "");
      return '<article class="asset-recipe-card"><div class="work-name">' + esc(s.title || s.id) + "</div>"
        + '<div class="work-meta" title="' + esc(s.description || "") + '">' + esc(meta) + "</div>"
        + '<div class="asset-item-ops" style="margin-top:8px"><button class="mini" type="button" data-asset-act="use-skill" data-skill-index="' + i + '"' + (s.hasRecipe ? "" : " disabled") + ">套用</button>"
        + '<button class="mini" type="button" data-asset-act="view-skill" data-skill-index="' + i + '">查看说明</button></div></article>';
    }).join("");
  }
  function saveCurrentPromptToLibrary() {
    var items = [];
    if (currentEngine === "image") {
      var it = String(imageState.prompt || "").trim();
      if (it) items.push({ text: it, engine: "image", mode: imageState.mode || "t2i" });
    } else {
      (state.prompts || []).forEach(function (p) {
        var t = String(p || "").trim();
        if (t && !items.some(function (x) { return x.text === t; })) items.push({ text: t, engine: "video", mode: state.mode || "t2va" });
      });
    }
    if (!items.length) { toast("当前提示词为空，无法保存"); return; }
    var added = 0;
    items.forEach(function (item) {
      if ((assetLibrary.prompts || []).some(function (p) { return String(p.text || "").trim() === item.text; })) return;
      assetLibrary.prompts.unshift({
        id: assetLibUid("prm"),
        title: item.text.replace(/\s+/g, " ").slice(0, 32),
        text: item.text, engine: item.engine, mode: item.mode, createdAt: Date.now()
      });
      added++;
    });
    if (!added) { toast("当前提示词已在资产库"); return; }
    saveAssetLibrary();
    assetsKey = "";
    renderAssets();
    toast("已保存 " + added + " 条提示词到资产库");
  }
  function saveCurrentRefsToLibrary() {
    var candidates = [];
    function add(path, kind) {
      var p = String(path || "").trim();
      if (!p) return;
      candidates.push({ path: p, kind: kind });
    }
    (state.keyframes || []).forEach(function (x) { add(x, "关键帧"); });
    add(state.lastImage, "尾帧");
    add(state.commonRefAudio, "参考音频");
    (state.refImages || []).forEach(function (x) { add(x, "参考图"); });
    (state.refVideos || []).forEach(function (x) { add(x, "参考视频"); });
    (state.refAudios || []).forEach(function (x) { add(x, "参考音频"); });
    (state.loras || []).forEach(function (x) { add(x && x.path, "LoRA"); });
    (imageState.images || []).forEach(function (x) { add(x, "参考图"); });
    if (!candidates.length) { toast("当前创作台没有可收藏的参考素材或 LoRA"); return; }
    var added = 0;
    candidates.forEach(function (c) {
      var dup = (assetLibrary.refs || []).some(function (r) { return r.kind === c.kind && normAssetPath(r.path) === normAssetPath(c.path); });
      if (dup) return;
      var now = Date.now();
      assetLibrary.refs.unshift({
        id: assetLibUid("ref"), name: pathBaseName(c.path) || c.path, path: c.path, kind: c.kind,
        category: "other", note: "", source: "current", createdAt: now, addedAt: now
      });
      added++;
    });
    if (!added) { toast("当前参考素材已在资产库中"); return; }
    saveAssetLibrary();
    assetsKey = "";
    renderAssets();
    toast("已收藏 " + added + " 个参考素材到资产库");
  }

  function importRefAssets(paths) {
    var files = (paths || []).map(function (p) { return String(p || "").trim(); }).filter(Boolean);
    if (!files.length) return 0;
    var added = 0, now = Date.now();
    files.forEach(function (path) {
      var kind = refKindFromExt(path);
      if (!kind) return;
      var dup = (assetLibrary.refs || []).some(function (r) { return normAssetPath(r.path) === normAssetPath(path); });
      if (dup) return;
      assetLibrary.refs.push({
        id: assetLibUid("ref"), name: pathBaseName(path) || path, path: path, kind: kind,
        category: "other", note: "", source: "import", createdAt: now, addedAt: now
      });
      added++;
    });
    if (!added) { toast("所选素材已在参考素材库中（仅支持图片 / 视频 / 音频）"); return 0; }
    saveAssetLibrary();
    assetsKey = "";
    renderAssets();
    toast("已导入 " + added + " 个参考素材");
    return added;
  }
  function pickImportRefAssets() {
    pickFilesJS("any", true).then(function (r) {
      if (!r || !r.ok || !r.paths || !r.paths.length) return;
      importRefAssets(r.paths);
    });
  }
  function refFilterValues() {
    return {
      q: String(($("assetRefSearch") || {}).value || "").trim().toLowerCase(),
      type: String(($("assetRefType") || {}).value || "all"),
      cat: String(($("assetRefCategory") || {}).value || "all")
    };
  }
  function filteredAssetRefs(allRefs) {
    var f = refFilterValues();
    return (allRefs || []).filter(function (r) {
      if (f.type !== "all" && refMediaType(r.kind) !== f.type) return false;
      if (f.cat !== "all" && String(r.category || "other") !== f.cat) return false;
      if (!f.q) return true;
      var hay = (String(r.name || "") + " " + String(r.path || "") + " " + String(r.note || "") + " " + String(r.kind || "")).toLowerCase();
      return hay.indexOf(f.q) >= 0;
    });
  }
  function syncRefsBulkUI() {
    var all = assetRefAll || [], view = assetRefView || [];
    var savedIds = {};
    all.forEach(function (r) { if (r && r.saved) savedIds[String(r.id)] = 1; });
    Object.keys(assetRefSel).forEach(function (id) { if (!savedIds[id]) delete assetRefSel[id]; });
    var selN = Object.keys(assetRefSel).length;
    var info = $("assetRefsSelInfo");
    if (info) info.textContent = "已选 " + selN + " 项";
    var del = $("assetRefsDeleteSel");
    if (del) { del.disabled = selN === 0; del.textContent = selN ? "移除所选（" + selN + "）" : "移除所选"; }
    var clr = $("assetRefsClearAll");
    if (clr) clr.disabled = Object.keys(savedIds).length === 0;
    var allBox = $("assetRefsSelectAll");
    if (allBox) {
      var viewSaved = view.filter(function (r) { return r && r.saved; }).map(function (r) { return String(r.id); });
      var picked = viewSaved.filter(function (id) { return !!assetRefSel[id]; }).length;
      allBox.disabled = viewSaved.length === 0;
      allBox.checked = viewSaved.length > 0 && picked === viewSaved.length;
      allBox.indeterminate = picked > 0 && picked < viewSaved.length;
    }
  }
  function loadAssetRefThumbs() {
    var a = lazyApi();
    if (!a || typeof a.readImageDataUrl !== "function") return;
    var nodes = document.querySelectorAll("#assetRefsGrid [data-ref-thumb]");
    Array.prototype.forEach.call(nodes, function (el) {
      var idx = Number(el.getAttribute("data-ref-thumb"));
      var ref = assetRefView[idx];
      if (!ref || refMediaType(ref.kind) !== "image") return;
      var key = normAssetPath(ref.path);
      function show(url) {
        if (url && url.indexOf("data:image/") === 0) el.innerHTML = '<img src="' + url + '" alt="">';
      }
      if (refThumbCache[key]) { if (refThumbCache[key] !== "__miss__") show(refThumbCache[key]); return; }
      try {
        a.readImageDataUrl(ref.path).then(function (r) {
          if (r && r.ok && r.dataUrl) { refThumbCache[key] = r.dataUrl; show(r.dataUrl); }
          else refThumbCache[key] = "__miss__";
        }).catch(function () { refThumbCache[key] = "__miss__"; });
      } catch (e) { refThumbCache[key] = "__miss__"; }
    });
  }
  function renderAssetRefsView(allRefs) {
    var filtered = filteredAssetRefs(allRefs);
    assetRefAll = allRefs;
    assetRefView = filtered;
    var grid = $("assetRefsGrid"), empty = $("assetRefsEmpty");
    if (grid) grid.innerHTML = filtered.map(assetRefCardHtml).join("");
    if (empty) {
      empty.hidden = filtered.length > 0;
      empty.textContent = allRefs.length === 0
        ? "暂无参考素材记录。点击「导入参考素材」添加本地图片 / 视频 / 音频，或在创作台添加参考后收藏；也可把文件拖到本区域导入。"
        : (filtered.length === 0 ? "没有符合当前筛选条件的参考素材。" : empty.textContent);
    }
    var meta = $("assetRefsMeta");
    if (meta) {
      var savedN = allRefs.filter(function (r) { return r && r.saved; }).length;
      meta.textContent = "共 " + filtered.length + " 个参考素材" + (allRefs.length !== filtered.length ? "（全部 " + allRefs.length + "）" : "")
        + " · 可移除登记 " + savedN + " 条 · 只登记绝对路径，不复制文件";
    }
    syncRefsBulkUI();
    var panel = document.querySelector('#page-works [data-asset-panel="refs"]');
    if (panel && !panel.hidden) loadAssetRefThumbs();
  }
  function applyAssetPromptToForm(item) {
    if (!item) return;
    var text = String(item.text || "").trim();
    if (!text) { toast("提示词为空"); return; }
    var engine = item.engine === "image" ? "image" : (item.engine === "video" ? "video" : currentEngine);
    if (engine === "image") {
      if (currentEngine !== "image") setEngine("image");
      imageState.prompt = text;
      renderImageAll();
    } else {
      if (currentEngine !== "video") setEngine("video");
      if (!Array.isArray(state.prompts) || !state.prompts.length) state.prompts = [""];
      state.prompts[0] = text;
      state.sharedPrompt = true;
      normalize();
      renderAll();
    }
    setPage("generate");
    toast("已填入提示词");
  }
  function applyAssetRefToForm(kind, path) {
    var p = String(path || "").trim();
    if (!p) return;
    if (kind === "LoRA") {
      if (addLoraPath(p, true)) {
        if (currentEngine !== "video") setEngine("video");
        setPage("generate");
        toast("已加入视频生成 LoRA：" + pathBaseName(p));
      } else toast("该 LoRA 已在列表中");
      return;
    }
    if (kind === "参考图" && currentEngine === "image") {
      if (imageState.images.length >= 10) { toast("参考图最多 10 张"); return; }
      imageState.mode = "edit";
      imageState.images.push(p);
      renderImageAll();
      setPage("generate");
      toast("已加入图像编辑参考图：" + pathBaseName(p));
      return;
    }
    if (currentEngine !== "video") setEngine("video");
    if (kind === "参考图") {
      if (state.mode !== "ref2va") state.mode = "ref2va";
      if (state.refImages.length >= 9) { toast("图片参考最多 9 张"); return; }
      state.refImages.push(p);
    } else if (kind === "关键帧") {
      state.mode = "fl2va";
      state.keyframes.push(p);
    } else if (kind === "尾帧") {
      state.mode = "fl2va";
      state.lastImage = p;
    } else if (kind === "参考视频") {
      if (state.mode !== "ref2va") state.mode = "ref2va";
      if (state.refVideos.length >= 3) { toast("视频参考最多 3 个"); return; }
      state.refVideos.push(p);
    } else if (kind === "参考音频") {
      if (state.mode !== "ref2va") state.mode = "ref2va";
      if (state.refAudios.length >= 3) { toast("音频参考最多 3 个"); return; }
      state.refAudios.push(p);
    } else {
      toast("不支持的参考素材类型：" + String(kind || ""));
      return;
    }
    normalize();
    renderAll();
    setPage("generate");
    toast("已加入当前生成：" + kind + " · " + pathBaseName(p));
  }
  function removeSavedAssetRef(id) {
    confirmDialog({
      title: "移除参考素材",
      body: "将从资产库移除该参考素材登记（只移除登记，不删除原文件），不可撤销。",
      okText: "移除", cancelText: "取消", danger: true, defaultCancel: true
    }).then(function (res) {
      if (!res || !res.accepted) return;
      assetLibrary.refs = (assetLibrary.refs || []).filter(function (r) { return String(r.id) !== String(id); });
      delete assetRefSel[String(id)];
      saveAssetLibrary();
      assetsKey = "";
      renderAssets();
      toast("已从资产库移除参考素材（不删除原文件）");
    });
  }
  function removeSavedAssetRefs(ids) {
    var idSet = {};
    (ids || []).forEach(function (id) { idSet[String(id)] = 1; });
    var items = (assetLibrary.refs || []).filter(function (r) { return idSet[String(r.id)]; });
    if (!items.length) { toast("没有可移除的参考素材"); return; }
    var sample = items.slice(0, 4).map(function (r) { return " · " + (r.name || pathBaseName(r.path) || r.path); }).join("\n")
      + (items.length > 4 ? "\n · … 等共 " + items.length + " 个" : "");
    confirmDialog({
      title: "批量移除参考素材",
      body: "将从素材库移除以下 " + items.length + " 个参考素材（只移除登记，不删除原文件）：\n" + sample,
      okText: "移除 " + items.length + " 项", cancelText: "取消", danger: true, defaultCancel: true
    }).then(function (res) {
      if (!res || !res.accepted) return;
      assetLibrary.refs = (assetLibrary.refs || []).filter(function (r) { return !idSet[String(r.id)]; });
      items.forEach(function (r) { delete assetRefSel[String(r.id)]; });
      saveAssetLibrary();
      assetsKey = "";
      renderAssets();
      toast("已移除 " + items.length + " 个参考素材（不删除原文件）");
    });
  }
  function clearSavedAssetRefs() {
    var items = (assetLibrary.refs || []).slice();
    if (!items.length) { toast("暂无参考素材可清空"); return; }
    confirmDialog({
      title: "清空参考素材",
      body: "将从素材库移除全部 " + items.length + " 个已导入 / 收藏的参考素材登记（只移除登记，不删除原文件），不可撤销。",
      okText: "清空全部", cancelText: "取消", danger: true, defaultCancel: true
    }).then(function (res) {
      if (!res || !res.accepted) return;
      assetLibrary.refs = [];
      assetRefSel = {};
      saveAssetLibrary();
      assetsKey = "";
      renderAssets();
      toast("已清空 " + items.length + " 个参考素材登记（不删除原文件）");
    });
  }
  function removeSavedPrompt(id) {
    confirmDialog({
      title: "删除已保存提示词",
      body: "将删除该条已保存的提示词（不影响任务队列与临时记录），不可撤销。",
      okText: "删除", cancelText: "取消", danger: true, defaultCancel: true
    }).then(function (res) {
      if (!res || !res.accepted) return;
      assetLibrary.prompts = (assetLibrary.prompts || []).filter(function (p) { return String(p.id) !== String(id); });
      delete assetPromptSel[String(id)];
      saveAssetLibrary();
      assetsKey = "";
      renderAssets();
      toast("已删除已保存提示词");
    });
  }
  function removeSavedPrompts(ids) {
    var idSet = {};
    (ids || []).forEach(function (id) { idSet[String(id)] = 1; });
    var items = (assetLibrary.prompts || []).filter(function (p) { return idSet[String(p.id)]; });
    if (!items.length) { toast("没有可删除的已保存提示词"); return; }
    confirmDialog({
      title: "批量删除提示词",
      body: "将删除以下 " + items.length + " 条已保存的提示词（不影响任务队列与临时记录），不可撤销。",
      okText: "删除 " + items.length + " 条", cancelText: "取消", danger: true, defaultCancel: true
    }).then(function (res) {
      if (!res || !res.accepted) return;
      assetLibrary.prompts = (assetLibrary.prompts || []).filter(function (p) { return !idSet[String(p.id)]; });
      items.forEach(function (p) { delete assetPromptSel[String(p.id)]; });
      saveAssetLibrary();
      assetsKey = "";
      renderAssets();
      toast("已删除 " + items.length + " 条已保存提示词");
    });
  }
  function clearSavedPrompts() {
    var items = (assetLibrary.prompts || []).slice();
    if (!items.length) { toast("暂无已保存提示词可清空"); return; }
    confirmDialog({
      title: "清空已保存提示词",
      body: "将删除全部 " + items.length + " 条已保存提示词（不影响任务队列与临时记录），不可撤销。",
      okText: "清空全部", cancelText: "取消", danger: true, defaultCancel: true
    }).then(function (res) {
      if (!res || !res.accepted) return;
      assetLibrary.prompts = [];
      assetPromptSel = {};
      saveAssetLibrary();
      assetsKey = "";
      renderAssets();
      toast("已清空 " + items.length + " 条已保存提示词");
    });
  }
  function promptTaskKey(p) {
    return (p.engine === "image" ? "image" : "video") + ":" + String(p.mode || "");
  }
  function promptTaskLabel(key) {
    var parts = String(key || "").split(":");
    return (parts[0] === "image" ? "图像" : "视频") + (parts[1] ? " · " + parts[1] : "");
  }
  function promptFilterValues() {
    return {
      q: String(($("assetPromptSearch") || {}).value || "").trim().toLowerCase(),
      scope: String(($("assetPromptScope") || {}).value || "all"),
      task: String(($("assetPromptTask") || {}).value || "all")
    };
  }
  function filteredAssetPrompts(allPrompts) {
    var f = promptFilterValues();
    return (allPrompts || []).filter(function (p) {
      if (f.scope === "saved" && !p.saved) return false;
      if (f.scope === "temp" && p.saved) return false;
      if (f.task !== "all" && promptTaskKey(p) !== f.task) return false;
      if (!f.q) return true;
      var hay = (String(p.text || "") + " " + String(p.title || "") + " " + String(p.meta || "") + " " + promptTaskLabel(promptTaskKey(p))).toLowerCase();
      return hay.indexOf(f.q) >= 0;
    });
  }
  function syncPromptsBulkUI() {
    var all = assetPromptAll || [], view = assetPromptView || [];
    var savedIds = {};
    all.forEach(function (p) { if (p && p.saved) savedIds[String(p.savedId)] = 1; });
    Object.keys(assetPromptSel).forEach(function (id) { if (!savedIds[id]) delete assetPromptSel[id]; });
    var selN = Object.keys(assetPromptSel).length;
    var info = $("assetPromptsSelInfo");
    if (info) info.textContent = "已选 " + selN + " 项";
    var del = $("assetPromptsDeleteSel");
    if (del) { del.disabled = selN === 0; del.textContent = selN ? "删除所选（" + selN + "）" : "删除所选"; }
    var clr = $("assetPromptsClearAll");
    if (clr) clr.disabled = Object.keys(savedIds).length === 0;
    var allBox = $("assetPromptsSelectAll");
    if (allBox) {
      var viewSaved = view.filter(function (p) { return p && p.saved && savedIds[String(p.savedId)]; }).map(function (p) { return String(p.savedId); });
      var picked = viewSaved.filter(function (id) { return !!assetPromptSel[id]; }).length;
      allBox.disabled = viewSaved.length === 0;
      allBox.checked = viewSaved.length > 0 && picked === viewSaved.length;
      allBox.indeterminate = picked > 0 && picked < viewSaved.length;
    }
  }
  function renderAssetPromptsView(allPrompts) {
    var taskSel = $("assetPromptTask");
    if (taskSel) {
      var cur = taskSel.value || "all";
      var keys = [];
      allPrompts.forEach(function (p) {
        var k = promptTaskKey(p);
        if (keys.indexOf(k) < 0) keys.push(k);
      });
      keys.sort();
      taskSel.innerHTML = '<option value="all">全部任务类型</option>' + keys.map(function (k) {
        return '<option value="' + esc(k) + '">' + esc(promptTaskLabel(k)) + "</option>";
      }).join("");
      taskSel.value = (cur === "all" || keys.indexOf(cur) >= 0) ? cur : "all";
    }
    var filtered = filteredAssetPrompts(allPrompts);
    assetPromptAll = allPrompts;
    assetPromptView = filtered;
    assetPromptsCache = filtered;
    var list = $("assetPromptsList"), empty = $("assetPromptsEmpty");
    if (list) list.innerHTML = filtered.map(assetPromptCardHtml).join("");
    if (empty) {
      empty.hidden = filtered.length > 0;
      empty.textContent = allPrompts.length === 0
        ? "暂无提示词记录。提交一次任务后，提示词会自动收录到这里。"
        : (filtered.length === 0 ? "没有符合当前筛选条件的提示词。" : empty.textContent);
    }
    var savedN = allPrompts.filter(function (p) { return p && p.saved; }).length;
    var tempN = allPrompts.length - savedN;
    var meta = $("assetPromptsMeta");
    if (meta) {
      var f = promptFilterValues();
      meta.textContent = "已保存 " + savedN + " 条 · 临时记录 " + tempN + " 条"
        + ((f.q || f.scope !== "all" || f.task !== "all") ? " · 筛选后 " + filtered.length + " 条" : "");
    }
    syncPromptsBulkUI();
  }
  function renderAssets() {
    var works = collectWorks();
    var refs = collectAssetRefs();
    var prompts = collectAssetPrompts();
    var recipes = collectAssetRecipes();
    var setCount = function (id, v) { var el = $(id); if (el) el.textContent = String(v); };
    setCount("ctxAssetWorksCount", works.length);
    setCount("ctxRefsCount", refs.length);
    setCount("ctxPromptsCount", prompts.length);
    updateAssetModelCount();
    renderAssetLoras();
    renderAssetSkills();
    var rf = refFilterValues(), pf = promptFilterValues();
    var key = [works.map(function (t) { return t.id + ":" + taskOutput(t); }).join(","),
      refs.map(function (r) { return (r.saved ? "S" : "T") + r.kind + ":" + r.path + ":" + (r.id || "") + ":" + (r.category || "") + ":" + (r.note || "") + ":" + (r.source || ""); }).join(","),
      prompts.map(function (p) { return (p.saved ? "S" : "T") + p.taskId + ":" + (p.savedId || "") + ":" + p.text + ":" + promptTaskKey(p); }).join(","),
      recipes.map(function (t) { return t.id + ":" + taskOutput(t); }).join(","),
      "rf=" + rf.q + "|" + rf.type + "|" + rf.cat,
      "pf=" + pf.q + "|" + pf.scope + "|" + pf.task].join("||");
    if (key === assetsKey) return;
    assetsKey = key;
    renderAssetRefsView(refs);
    renderAssetPromptsView(prompts);
    var recipesList = $("assetRecipesList"), recipesEmpty = $("assetRecipesEmpty");
    if (recipesList) recipesList.innerHTML = recipes.map(assetRecipeCardHtml).join("");
    if (recipesEmpty) recipesEmpty.hidden = recipes.length > 0;
  }
  function setAssetTab(tab, persist) {
    var valid = ["works", "refs", "prompts", "models"];
    var want = valid.indexOf(tab) >= 0 ? tab : "works";
    assetTab = want;
    if (persist !== false) writeUiPref(ASSET_TAB_KEY, want);
    document.querySelectorAll("[data-asset-tab]").forEach(function (b) {
      var on = b.getAttribute("data-asset-tab") === want;
      b.classList.toggle("active", on);
      b.setAttribute("aria-pressed", on ? "true" : "false");
    });
    document.querySelectorAll("[data-asset-panel]").forEach(function (p) {
      p.hidden = p.getAttribute("data-asset-panel") !== want;
    });
    if (want === "refs" || want === "prompts") { assetsKey = ""; renderAssets(); }
    if (want === "models") { loadAssetModels(); refreshLoraScan(); refreshSkills(); }
  }
  function findTaskById(id) {
    var list = (lastQueueList && Array.isArray(lastQueueList.tasks)) ? lastQueueList.tasks : queueTasks;
    for (var i = 0; i < (list || []).length; i++) if (String(list[i].id) === String(id)) return list[i];
    return null;
  }


  function pushUniqueRefPaths(arr, paths, max) {
    var added = 0, skipped = 0;
    (paths || []).forEach(function (path) {
      var p = String(path || "").trim();
      if (!p) { skipped++; return; }
      if (max && arr.length >= max) { skipped++; return; }
      var dup = arr.some(function (x) { return normAssetPath(x) === normAssetPath(p); });
      if (dup) { skipped++; return; }
      arr.push(p); added++;
    });
    return { added: added, skipped: skipped };
  }
  var ASSET_PICK_TARGETS = {
    keyframes: { label: "关键帧图片", kinds: ["image"], multi: true, engine: "video",
      apply: function (paths) {
        state.mode = "fl2va";
        var res = pushUniqueRefPaths(state.keyframes, paths, 0);
        if (res.added) { normalize(); renderAll(); }
        return res;
      } },
    lastImage: { label: "最终关键帧", kinds: ["image"], multi: false, engine: "video",
      apply: function (paths) {
        if (!paths.length) return { added: 0, skipped: 1 };
        state.mode = "fl2va"; state.lastImage = paths[0];
        normalize(); renderAll();
        return { added: 1, skipped: 0 };
      } },
    commonRefAudio: { label: "参考音频", kinds: ["audio"], multi: false, engine: "video",
      apply: function (paths) {
        if (!paths.length) return { added: 0, skipped: 1 };
        state.mode = "fl2va"; state.commonRefAudio = paths[0];
        normalize(); renderAll();
        return { added: 1, skipped: 0 };
      } },
    refImages: { label: "图片参考", kinds: ["image"], multi: true, engine: "video",
      apply: function (paths) {
        if (state.mode !== "ref2va") state.mode = "ref2va";
        var res = pushUniqueRefPaths(state.refImages, paths, 9);
        if (res.added) { normalize(); renderAll(); }
        return res;
      } },
    refVideos: { label: "视频参考", kinds: ["video"], multi: true, engine: "video",
      apply: function (paths) {
        if (state.mode !== "ref2va") state.mode = "ref2va";
        var res = pushUniqueRefPaths(state.refVideos, paths, 3);
        if (res.added) { normalize(); renderAll(); }
        return res;
      } },
    refAudios: { label: "音频参考", kinds: ["audio"], multi: true, engine: "video",
      apply: function (paths) {
        if (state.mode !== "ref2va") state.mode = "ref2va";
        var res = pushUniqueRefPaths(state.refAudios, paths, 3);
        if (res.added) { normalize(); renderAll(); }
        return res;
      } },
    imgRefImages: { label: "图像参考图", kinds: ["image"], multi: true, engine: "image",
      apply: function (paths) {
        imageState.mode = "edit";
        var res = pushUniqueRefPaths(imageState.images, paths, 10);
        if (res.added) renderImageAll();
        return res;
      } }
  };
  var assetPickState = { target: "", selected: {}, items: [] };
  function assetPickerCandidates(cfg) {
    return (assetLibrary.refs || []).filter(function (r) {
      return r && r.path && cfg.kinds.indexOf(refMediaType(r.kind)) >= 0;
    });
  }
  function renderAssetPicker() {
    var cfg = ASSET_PICK_TARGETS[assetPickState.target];
    if (!cfg) return;
    var items = assetPickerCandidates(cfg);
    assetPickState.items = items;
    var body = $("assetPickBody");
    var kindText = cfg.kinds.map(function (k) { return k === "image" ? "图片" : (k === "video" ? "视频" : "音频"); }).join(" / ");
    var hint = $("assetPickHint");
    if (hint) hint.textContent = (cfg.multi ? "只显示已导入 / 收藏的" + kindText + "素材；可多选，确认后累加写入（自动去重）。" : "只显示已导入 / 收藏的" + kindText + "素材；单选，确认后替换当前值。");
    if (body) {
      body.innerHTML = items.length
        ? items.map(function (r, i) {
            var on = !!assetPickState.selected[String(r.id)];
            var media = refMediaType(r.kind);
            var thumb = media === "image"
              ? '<span class="pick-thumb" data-pick-thumb="' + i + '">图片</span>'
              : '<span class="pick-thumb">' + (media === "video" ? "▶ 视频" : "♪ 音频") + "</span>";
            return '<button type="button" class="pick-item' + (on ? " selected" : "") + '" data-pick-id="' + esc(r.id) + '" aria-pressed="' + (on ? "true" : "false") + '">'
              + thumb + '<span class="pick-name">' + esc(r.name || pathBaseName(r.path)) + "</span>"
              + '<span class="pick-sub">' + esc(REF_CAT_LABEL[r.category || "other"]) + " · " + esc(r.path) + "</span></button>";
          }).join("")
        : '<div class="asset-pick-empty"><span>参考素材库中没有' + esc(kindText) + "素材。<br>请先在资产中心导入参考素材。</span></div>";
    }
    var n = Object.keys(assetPickState.selected).length;
    var sum = $("assetPickSummary");
    if (sum) sum.textContent = "已选 " + n + " 项";
    var confirmBtn = $("assetPickConfirmBtn");
    if (confirmBtn) confirmBtn.disabled = n === 0;
    var goBtn = $("assetPickGoImportBtn");
    if (goBtn) goBtn.hidden = items.length > 0;
    loadAssetPickerThumbs(items);
  }
  function loadAssetPickerThumbs(items) {
    var a = lazyApi();
    if (!a || typeof a.readImageDataUrl !== "function") return;
    (items || []).forEach(function (r, i) {
      if (refMediaType(r.kind) !== "image") return;
      var el = document.querySelector('#assetPickBody [data-pick-thumb="' + i + '"]');
      if (!el) return;
      var key = normAssetPath(r.path);
      function show(url) { if (url && url.indexOf("data:image/") === 0) el.innerHTML = '<img src="' + url + '" alt="">'; }
      if (refThumbCache[key]) { if (refThumbCache[key] !== "__miss__") show(refThumbCache[key]); return; }
      try {
        a.readImageDataUrl(r.path).then(function (res) {
          if (res && res.ok && res.dataUrl) { refThumbCache[key] = res.dataUrl; show(res.dataUrl); }
          else refThumbCache[key] = "__miss__";
        }).catch(function () { refThumbCache[key] = "__miss__"; });
      } catch (e) { refThumbCache[key] = "__miss__"; }
    });
  }
  function openAssetPicker(target) {
    var cfg = ASSET_PICK_TARGETS[target];
    if (!cfg) return;
    assetPickState = { target: target, selected: {}, items: [] };
    var title = $("assetPickTitle");
    if (title) title.textContent = "从素材库选择 · " + cfg.label;
    renderAssetPicker();
    var dlg = $("assetPickDialog");
    if (dlg && !dlg.open) dlg.showModal();
  }
  function closeAssetPicker() {
    var dlg = $("assetPickDialog");
    if (dlg && dlg.open) dlg.close();
    assetPickState = { target: "", selected: {}, items: [] };
  }
  function toggleAssetPick(id) {
    var cfg = ASSET_PICK_TARGETS[assetPickState.target];
    if (!cfg) return;
    var key = String(id || "");
    if (!key) return;
    if (!cfg.multi) {
      assetPickState.selected = assetPickState.selected[key] ? {} : (function () { var o = {}; o[key] = 1; return o; })();
    } else if (assetPickState.selected[key]) {
      delete assetPickState.selected[key];
    } else {
      assetPickState.selected[key] = 1;
    }
    renderAssetPicker();
  }
  function confirmAssetPick() {
    var cfg = ASSET_PICK_TARGETS[assetPickState.target];
    if (!cfg) return;
    var paths = (assetPickState.items || []).filter(function (r) { return assetPickState.selected[String(r.id)]; }).map(function (r) { return r.path; });
    if (!paths.length) { toast("请先勾选素材"); return; }
    if (cfg.engine === "video" && currentEngine !== "video") setEngine("video");
    if (cfg.engine === "image" && currentEngine !== "image") setEngine("image");
    var res = cfg.apply(paths) || { added: 0, skipped: paths.length };
    var label = cfg.multi ? "添加" : "选择";
    if (res.added > 0) {
      toast("已从素材库" + label + " " + res.added + " 项" + (res.skipped ? "（跳过 " + res.skipped + " 项重复或超限）" : ""));
    } else {
      toast("素材已在当前生成列表中或已达数量上限");
    }
    closeAssetPicker();
  }


  function minQueueButtonDefs(status) {
    if (status === "queued") return [["pause", "暂停"], ["stop", "停止"], ["delete", "删除"]];
    if (status === "paused") return [["resume", "开始"], ["stop", "停止"], ["delete", "删除"]];
    if (status === "stopped") return [["resume", "开始"], ["delete", "删除"]];
    if (status === "failed") return [["retry", "重试"], ["delete", "删除"]];
    if (status === "succeeded") return [["delete", "删除"]];
    return [];
  }
  function minQueueRowHtml(task) {
    var status = String(task.status || "queued");
    var name = qName(task), prompt = qPrompt(task);
    var ops = minQueueButtonDefs(status).map(function (item) {
      return '<button class="mini" type="button" data-minq-act="' + item[0] + '">' + item[1] + "</button>";
    });
    if (task.snapshot && typeof task.snapshot === "object") {
      ops.push('<button class="mini" type="button" data-minq-act="load">载入参数</button>');
    }
    var output = taskOutput(task);
    if (output) {
      ops.push('<button class="mini" type="button" data-minq-act="open">打开输出</button>');
    }
    return '<div class="minq-row" data-minq-id="' + esc(String(task.id || "")) + '">'
      + '<div class="minq-main"><span class="minq-seq">' + esc(String(task.seq || "")) + "</span>"
      + '<span class="minq-engine">' + esc(task.engine || "video") + "</span>"
      + '<span class="minq-name" title="' + esc(name) + '">' + esc(name) + "</span>"
      + '<span class="q-state q-' + esc(status) + '">' + esc(QUEUE_STATUS_LABELS[status] || status) + "</span>"
      + '<span class="minq-time">' + esc(qTime(task.createdAt)) + "</span></div>"
      + (prompt ? '<div class="minq-prompt" title="' + esc(prompt) + '">' + esc(prompt) + "</div>" : "")
      + '<div class="minq-ops">' + ops.join("") + "</div></div>";
  }
  function renderMinQueue(list) {
    var tasks = (list && Array.isArray(list.tasks)) ? list.tasks : [];
    var runningId = list && list.runningId;
    var runningTask = null, waiting = [];
    tasks.forEach(function (task) {
      if (task && task.id === runningId) runningTask = task;
      else if (task) waiting.push(task);
    });
    var summary = $("minQueueSummary");
    if (summary) {
      var active = tasks.filter(function (t) { return ["succeeded", "failed"].indexOf(String(t.status || "")) < 0; }).length;
      summary.textContent = "全部 " + tasks.length + " 个任务 · 未完成 " + active + " 个";
    }
    var runEl = $("minQueueRunning");
    if (runEl) {
      runEl.textContent = runningTask
        ? ("当前运行中：" + (runningTask.displayName || qName(runningTask) || "任务"))
        : "当前没有运行中的队列任务。";
    }
    var key = String(runningId || "") + "|" + waiting.map(function (t) {
      return [t.id, t.status, t.seq, qName(t), qTime(t.createdAt), taskOutput(t), t.snapshot ? "1" : "0"].join(":");
    }).join("||");
    if (key === minQueueKey) return;
    minQueueKey = key;
    var box = $("minQueueList"), empty = $("minQueueEmpty");
    if (box) box.innerHTML = waiting.map(minQueueRowHtml).join("");
    if (empty) empty.hidden = waiting.length > 0;
  }
  function minQueueAct(act, id) {
    var task = findTaskById(id);
    if (act === "load") {
      if (!task) { toast("未找到该任务记录"); return; }
      var dlg = $("minQueueDialog"); if (dlg && dlg.open) dlg.close();
      loadTaskSnapshot(task);
      return;
    }
    if (act === "open") {
      if (!task) { toast("未找到该任务记录"); return; }
      openOutputPath(taskOutput(task), false);
      return;
    }
    if (act === "delete") { queueAct("del", id); return; }
    queueAct(act, id);
  }
  function bindMinQueue() {
    var dlg = $("minQueueDialog"); if (!dlg) return;
    if ($("minQueueBtn")) $("minQueueBtn").onclick = function () {
      if (!dlg.open) dlg.showModal();
      refreshQueue().then(function (list) {
        if (list) renderMinQueue(list);
        var box = $("minQueueList"); if (box) box.scrollTop = 0;
      });
    };
    if ($("minQueueCloseBtn")) $("minQueueCloseBtn").onclick = function () { dlg.close(); };
    dlg.addEventListener("cancel", function (e) { e.preventDefault(); dlg.close(); });
    dlg.addEventListener("click", function (e) { if (e.target === dlg) dlg.close(); });
    if ($("minQueueRefreshBtn")) $("minQueueRefreshBtn").onclick = function () {
      minQueueKey = "";
      refreshQueue().then(function () { toast("队列已刷新"); });
    };
    if ($("minQueueClearBtn")) $("minQueueClearBtn").onclick = function () {
      if ($("clearFinishedBtn")) $("clearFinishedBtn").click();
    };
    if ($("minQueueOpenFullBtn")) $("minQueueOpenFullBtn").onclick = function () {
      dlg.close();
      setShell("workbench", true, true);
      setPage("queue");
    };
    var list = $("minQueueList");
    if (list) list.addEventListener("click", function (e) {
      var btn = e.target && e.target.closest ? e.target.closest("button[data-minq-act]") : null;
      if (!btn) return;
      var row = btn.closest("[data-minq-id]"); if (!row) return;
      minQueueAct(btn.getAttribute("data-minq-act"), row.getAttribute("data-minq-id"));
    });
  }


  var skillViewCurrentId = "";
  function skillRecipeSummary(recipe) {
    if (!recipe || typeof recipe !== "object") return "无配方（仅说明文档）";
    var parts = [];
    if (recipe.engine) parts.push(recipe.engine === "image" ? "图像" : "视频");
    if (recipe.mode) parts.push(String(recipe.mode));
    if (recipe.size) parts.push(String(recipe.size).replace(",", "×"));
    if (recipe.engine === "image") {
      if (recipe.steps) parts.push(recipe.steps + " 步");
      if (recipe.prompt) parts.push(String(recipe.prompt).replace(/\s+/g, " ").slice(0, 24));
    } else {
      if (recipe.duration) parts.push(recipe.duration + " 秒");
      var p0 = Array.isArray(recipe.prompts) && recipe.prompts.length ? String(recipe.prompts[0] || "") : "";
      if (p0) parts.push(p0.replace(/\s+/g, " ").slice(0, 24));
      if (Array.isArray(recipe.loras) && recipe.loras.length) parts.push("LoRA ×" + recipe.loras.length);
    }
    return parts.join(" · ") || "含配方";
  }
  function renderCtxSkills() {
    var box = $("ctxSkillsList"); if (!box) return;
    var withRecipe = (skills || []).filter(function (s) { return s.hasRecipe; });
    box.innerHTML = withRecipe.length
      ? withRecipe.map(function (s) {
          var idx = skills.indexOf(s);
          return '<button class="ctx-recipe-btn" type="button" data-ctx-skill-apply="' + idx + '" title="' + esc(s.description || "") + '"><span>' + esc(s.title || s.id) + '</span><span>套用 →</span></button>';
        }).join("")
      : '<div class="ctx-note">暂无带配方的技能。</div>';
  }
  function renderSkills() {
    var box = $("skillsList"); if (!box) return;
    var list = skills || [];
    var withRecipe = list.filter(function (s) { return s.hasRecipe; });
    var allEl = $("ctxSkillsAll"), recEl = $("ctxSkillsRecipe"), userEl = $("ctxSkillsUser");
    if (allEl) allEl.textContent = String(list.length);
    if (recEl) recEl.textContent = String(withRecipe.length);
    if (userEl) userEl.textContent = String(list.filter(function (s) { return s.source !== "builtin"; }).length);
    var navCount = $("skillsNavCount");
    if (navCount) { navCount.hidden = list.length === 0; navCount.textContent = String(list.length); }
    var summary = $("skillsSummary");
    if (summary) summary.textContent = list.length + " 个技能 · 带配方 " + withRecipe.length + " 个" + (skillsDir ? " · 技能目录：" + skillsDir : "");
    var empty = $("skillsEmpty"); if (empty) empty.hidden = list.length > 0;
    box.innerHTML = list.map(function (s, idx) {
      var builtin = s.source === "builtin";
      var tags = (s.tags || []).map(function (t) { return '<span class="skill-tag">' + esc(t) + "</span>"; }).join("");
      return '<article class="skill-card" data-skill-id="' + esc(s.id) + '">'
        + '<div class="skill-head"><span class="skill-title">' + esc(s.title || s.name || s.id) + "</span>"
        + '<span class="skill-badge' + (builtin ? "" : " user") + '">' + (builtin ? "内置示例" : "用户技能") + "</span>"
        + (s.version ? '<span class="skill-ver">v' + esc(s.version) + "</span>" : "")
        + (s.hasRecipe ? "" : '<span class="skill-ver">仅说明</span>') + "</div>"
        + '<div class="skill-desc">' + esc(s.description || "（无描述）") + "</div>"
        + (tags ? '<div class="skill-tags">' + tags + "</div>" : "")
        + '<div class="skill-recipe-line" title="' + esc(skillRecipeSummary(s.recipe)) + '">' + esc(skillRecipeSummary(s.recipe)) + "</div>"
        + (s.error ? '<div class="skill-recipe-line err">' + esc(s.error) + "</div>" : "")
        + '<div class="skill-actions">'
        + '<button class="mini" type="button" data-skill-action="apply" data-skill-index="' + idx + '"' + (s.hasRecipe ? "" : " disabled") + ">套用到生成页</button>"
        + '<button class="mini" type="button" data-skill-action="view" data-skill-index="' + idx + '">查看说明</button>'
        + '<button class="mini" type="button" data-skill-action="export" data-skill-index="' + idx + '">导出</button>'
        + (builtin ? "" : '<button class="mini danger" type="button" data-skill-action="delete" data-skill-index="' + idx + '">删除</button>')
        + "</div></article>";
    }).join("");
    renderCtxSkills();
    renderAssetSkills();
  }
  function refreshSkills(showToast) {
    var a = lazyApi(); if (!a || typeof a.skillList !== "function") return Promise.resolve([]);
    return a.skillList().then(function (r) {
      if (r && r.ok && Array.isArray(r.skills)) {
        skills = r.skills;
        if (r.dir) skillsDir = String(r.dir);
      } else if (Array.isArray(r)) {
        skills = r;
      } else {
        skills = [];
      }
      renderSkills();
      renderMinSkills();
      updateAssetModelCount();
      if (showToast) toast("技能库已刷新（" + skills.length + " 个）");
      return skills;
    }).catch(function () {
      skills = [];
      renderSkills(); renderMinSkills(); updateAssetModelCount();
      return [];
    });
  }
  function renderMinSkills() {
    var box = $("minSkillsList"), empty = $("minSkillsEmpty"), summary = $("minSkillsSummary");
    var list = skills || [];
    var withRecipe = list.filter(function (s) { return s.hasRecipe; });
    if (summary) summary.textContent = "共 " + list.length + " 个技能 · 带配方 " + withRecipe.length + " 个";
    if (empty) empty.hidden = withRecipe.length > 0;
    if (!box) return;
    box.innerHTML = withRecipe.map(function (s) {
      var idx = list.indexOf(s);
      var engine = s.recipe && s.recipe.engine === "image" ? "image" : "video";
      return '<div class="minq-row" data-min-skill-idx="' + idx + '">'
        + '<div class="minq-main"><span class="minq-engine">' + engine + '</span><span class="minq-name">' + esc(s.title || s.id) + "</span>"
        + '<span class="minq-time">' + esc(s.version ? "v" + s.version : "") + "</span></div>"
        + '<div class="minq-prompt">' + esc(s.description || "") + "</div>"
        + '<div class="minq-ops"><button class="mini" type="button" data-min-skill-act="apply">套用到创作台</button></div></div>';
    }).join("");
  }
  function applySkill(skill) {
    if (!skill) return;
    if (!skill.recipe || typeof skill.recipe !== "object") { toast("该技能没有配方（仅说明文档）"); return; }
    var recipe = clone(skill.recipe);
    var engine = recipe.engine === "image" ? "image" : "video";
    if (engine === "image") {
      delete recipe.engine;
      imageState = Object.assign(clone(IMAGE_DEFAULT), recipe);
      if (!Array.isArray(imageState.images)) imageState.images = [];
      if (imageState.mode !== "edit") imageState.mode = "t2i";
      imageState.engine = "image";
      stateByEngine.image = imageState;
      setEngine("image");
      renderImageAll();
    } else {
      delete recipe.engine;
      state = mergeLoadedConfig(recipe);
      normalize();
      stateByEngine.video = state;
      setEngine("video");
      renderAll();
    }
    setPage("generate");
    updateTaskIntro();
    syncTaskCtxUi();
    toast("已应用技能：" + (skill.title || skill.id));
  }
  function viewSkill(skill) {
    if (!skill) return;
    skillViewCurrentId = skill.id;
    $("skillViewTitle").textContent = "技能 · " + (skill.title || skill.name || skill.id);
    $("skillViewMeta").innerHTML =
      "<b>标识</b><span>" + esc(skill.id) + "</span>"
      + "<b>来源</b><span>" + (skill.source === "builtin" ? "内置示例" : "用户技能 / 导入") + "</span>"
      + "<b>描述</b><span>" + esc(skill.description || "—") + "</span>"
      + "<b>标签</b><span>" + esc((skill.tags || []).join("、") || "—") + "</span>"
      + "<b>目录</b><span>" + esc(skill.dir || "—") + "</span>";
    $("skillViewBody").textContent = skill.body || "（无正文）";
    $("skillViewRecipe").textContent = skill.recipe ? JSON.stringify(skill.recipe, null, 2) : "（该技能没有配方）";
    $("skillViewApplyBtn").disabled = !skill.hasRecipe;
    $("skillViewDialog").showModal();
  }
  function exportSkill(skill) {
    if (!skill) return;
    var a = lazyApi(); if (!a) return;
    if (typeof a.pickSaveFile !== "function" || typeof a.skillExport !== "function") { toast("当前版本不支持导出技能"); return; }
    a.pickSaveFile(skill.id + ".skill.json").then(function (r) {
      var dest = (r && r.ok && r.path) ? r.path : "";
      if (!dest) return;
      return a.skillExport(skill.id, dest).then(function (res) {
        if (res && res.ok) toast("已导出技能：" + dest);
        else toast(((res && res.errors) || ["导出失败"]).join("；"));
      });
    }).catch(function (e) { toast("导出失败：" + String(e)); });
  }
  function handleSkillImportResult(r, okPrefix) {
    if (!r || !r.ok) { toast(((r && r.errors) || ["安装失败"]).join("；")); return false; }
    var n = Array.isArray(r.imported) ? r.imported.length : 0;
    var sk = Array.isArray(r.skipped) ? r.skipped.length : 0;
    if (!n) { toast("安装失败：未导入任何技能" + (sk ? "（跳过 " + sk + " 个）" : "")); return false; }
    toast(okPrefix + " " + n + " 个技能" + (sk ? "，跳过 " + sk + " 个" : ""));
    return true;
  }
  function importSkillsZip() {
    var a = lazyApi(); if (!a || typeof a.skillImportZip !== "function") return;
    pickFilesJS("any", false).then(function (pick) {
      if (!pick.ok || !pick.paths || !pick.paths.length) return;
      return a.skillImportZip(pick.paths[0]).then(function (r) {
        if (handleSkillImportResult(r, "已从 ZIP 安装")) refreshSkills();
      });
    }).catch(function (e) { toast("ZIP 安装失败：" + String(e)); });
  }
  function importSkillsFolder() {
    var a = lazyApi(); if (!a || typeof a.skillImportFolder !== "function" || typeof a.pickFolder !== "function") return;
    a.pickFolder().then(function (pick) {
      if (!pick || !pick.ok || !pick.path) return;
      return a.skillImportFolder(pick.path).then(function (r) {
        if (handleSkillImportResult(r, "已导入")) refreshSkills();
      });
    }).catch(function (e) { toast("导入失败：" + String(e)); });
  }
  function importSkillsFile() {
    var a = lazyApi(); if (!a || typeof a.skillImportFile !== "function") return;
    pickFilesJS("any", false).then(function (pick) {
      if (!pick.ok || !pick.paths || !pick.paths.length) return;
      return a.skillImportFile(pick.paths[0]).then(function (r) {
        if (r && r.ok) {
          var sk = r.skill || {};
          toast("已导入技能：" + (sk.title || sk.id || ""));
          refreshSkills();
        } else toast(((r && r.errors) || ["导入失败"]).join("；"));
      });
    }).catch(function (e) { toast("导入失败：" + String(e)); });
  }
  function openSkillInstallUrlDialog() {
    var dlg = $("skillInstallUrlDialog"); if (!dlg) return;
    $("skillInstallUrlInput").value = "";
    if (!dlg.open) dlg.showModal();
    setTimeout(function () { try { $("skillInstallUrlInput").focus(); } catch (e) {} }, 30);
  }
  function installSkillFromUrl() {
    var a = lazyApi(); if (!a || typeof a.skillInstallUrl !== "function") return;
    var url = String($("skillInstallUrlInput").value || "").trim();
    if (!url) { toast("请输入技能链接"); return; }
    if (!/^https?:\/\//i.test(url) && !/^github\.com\//i.test(url) && !/^www\.github\.com\//i.test(url)) {
      toast("仅支持 http(s) 链接"); return;
    }
    var btn = $("skillInstallUrlConfirm");
    if (btn) btn.disabled = true;
    a.skillInstallUrl(url).then(function (r) {
      if (btn) btn.disabled = false;
      if (handleSkillImportResult(r, "已从链接安装")) {
        var dlg = $("skillInstallUrlDialog"); if (dlg && dlg.open) dlg.close();
        refreshSkills();
      }
    }).catch(function (e) { if (btn) btn.disabled = false; toast("安装失败：" + String(e)); });
  }
  function currentSkillRecipe() {
    if (currentEngine === "image") {
      var r = clone(imageState);
      r.engine = "image";
      return r;
    }
    var v = clone(state);
    v.engine = "video";
    return v;
  }
  function openNewSkillDialog() {
    var dlg = $("skillNewDialog"); if (!dlg) return;
    $("skillNewTitleInput").value = "";
    $("skillNewIdInput").value = "";
    $("skillNewDescInput").value = "";
    $("skillNewVersionInput").value = "1.0.0";
    $("skillNewTagsInput").value = "";
    $("skillNewBodyInput").value = "";
    $("skillNewIncludeRecipe").checked = true;
    if (!dlg.open) dlg.showModal();
    setTimeout(function () { try { $("skillNewTitleInput").focus(); } catch (e) {} }, 30);
  }
  function createSkillFromForm() {
    var a = lazyApi(); if (!a || typeof a.skillCreate !== "function") return;
    var title = String($("skillNewTitleInput").value || "").trim();
    var id = String($("skillNewIdInput").value || "").trim().toLowerCase();
    var description = String($("skillNewDescInput").value || "").trim();
    var version = String($("skillNewVersionInput").value || "").trim() || "1.0.0";
    var tags = String($("skillNewTagsInput").value || "").split(/[,，]/).map(function (s) { return s.trim(); }).filter(Boolean);
    var body = String($("skillNewBodyInput").value || "");
    if (!title) { toast("请填写技能名称"); return; }
    if (!/^[a-z0-9_-]{2,48}$/.test(id)) { toast("技能标识只能包含小写字母、数字、- 与 _，长度 2–48"); return; }
    if (!description) { toast("请填写一句话描述"); return; }
    var recipe = $("skillNewIncludeRecipe").checked ? currentSkillRecipe() : null;
    var payload = { id: id, name: id, title: title, description: description, version: version, author: "", tags: tags, body: body, recipe: recipe };
    a.skillCreate(payload).then(function (r) {
      if (!r || !r.ok) { toast(((r && r.errors) || ["创建失败"]).join("；")); return; }
      var dlg = $("skillNewDialog"); if (dlg && dlg.open) dlg.close();
      var created = r.skill || {};
      toast("已创建技能：" + (created.title || created.id || id));
      refreshSkills();
    }).catch(function (e) { toast("创建失败：" + String(e)); });
  }
  function openSkillsDir() {
    if (!skillsDir) { toast("技能目录尚未加载，请先刷新技能库"); return; }
    openOutputPath(skillsDir, false);
  }
  function deleteSkillWithConfirm(skill) {
    if (!skill) return;
    if (skill.source === "builtin") { toast("内置示例技能不可删除"); return; }
    confirmDialog({
      title: "删除技能",
      body: "将删除用户技能「" + (skill.title || skill.id) + "」及其目录（不可撤销，但会保留已导出的 .skill.json 备份）。",
      okText: "删除", cancelText: "取消", danger: true, defaultCancel: true
    }).then(function (res) {
      if (!res || !res.accepted) return;
      var a = lazyApi(); if (!a || typeof a.skillDelete !== "function") return;
      a.skillDelete(skill.id).then(function (r) {
        if (r && r.ok) { toast("已删除技能：" + (skill.title || skill.id)); refreshSkills(); }
        else toast(((r && r.errors) || ["删除失败"]).join("；"));
      }).catch(function (e) { toast("删除失败：" + String(e)); });
    });
  }
  function bindSkills() {
    if ($("skillsBtn")) $("skillsBtn").onclick = function () { setPage("skills"); };
    function bindClick(id, fn) { var el = $(id); if (el) el.onclick = fn; }
    bindClick("skillsRefreshBtn", function () { refreshSkills(true); });
    bindClick("ctxSkillsRefreshBtn", function () { refreshSkills(true); });
    bindClick("assetSkillsRefreshBtn", function () { refreshSkills(true); });
    bindClick("skillsInstallUrlBtn", openSkillInstallUrlDialog);
    bindClick("ctxSkillsInstallUrlBtn", openSkillInstallUrlDialog);
    bindClick("skillsImportZipBtn", importSkillsZip);
    bindClick("ctxSkillsImportZipBtn", importSkillsZip);
    bindClick("skillsImportFolderBtn", importSkillsFolder);
    bindClick("skillsImportFileBtn", importSkillsFile);
    bindClick("skillsNewBtn", openNewSkillDialog);
    bindClick("ctxSkillsNewBtn", openNewSkillDialog);
    bindClick("skillsOpenDirBtn", openSkillsDir);
    bindClick("ctxSkillsOpenDirBtn", openSkillsDir);
    var list = $("skillsList");
    if (list) list.addEventListener("click", function (e) {
      var btn = e.target && e.target.closest ? e.target.closest("button[data-skill-action]") : null;
      if (!btn) return;
      var card = btn.closest("[data-skill-id]"); if (!card) return;
      var id = card.getAttribute("data-skill-id");
      var skill = (skills || []).filter(function (s) { return String(s.id) === String(id); })[0];
      if (!skill) return;
      var act = btn.getAttribute("data-skill-action");
      if (act === "apply") applySkill(skill);
      else if (act === "view") viewSkill(skill);
      else if (act === "export") exportSkill(skill);
      else if (act === "delete") deleteSkillWithConfirm(skill);
    });
    var ctxList = $("ctxSkillsList");
    if (ctxList) ctxList.addEventListener("click", function (e) {
      var btn = e.target && e.target.closest ? e.target.closest("[data-ctx-skill-apply]") : null;
      if (!btn) return;
      var idx = Number(btn.getAttribute("data-ctx-skill-apply"));
      if (skills[idx]) applySkill(skills[idx]);
    });

    bindClick("skillViewCloseBtn", function () { var d = $("skillViewDialog"); if (d) d.close(); });
    bindClick("skillViewApplyBtn", function () {
      var skill = (skills || []).filter(function (s) { return String(s.id) === skillViewCurrentId; })[0];
      var d = $("skillViewDialog"); if (d) d.close();
      if (skill) applySkill(skill);
    });
    bindClick("skillViewExportBtn", function () {
      var skill = (skills || []).filter(function (s) { return String(s.id) === skillViewCurrentId; })[0];
      if (skill) exportSkill(skill);
    });
    bindClick("skillInstallUrlCloseBtn", function () { var d = $("skillInstallUrlDialog"); if (d) d.close(); });
    bindClick("skillInstallUrlCancelBtn", function () { var d = $("skillInstallUrlDialog"); if (d) d.close(); });
    bindClick("skillInstallUrlConfirm", installSkillFromUrl);
    var urlInput = $("skillInstallUrlInput");
    if (urlInput) urlInput.addEventListener("keydown", function (e) { if (e.key === "Enter") { e.preventDefault(); installSkillFromUrl(); } });
    bindClick("skillNewCloseBtn", function () { var d = $("skillNewDialog"); if (d) d.close(); });
    bindClick("skillNewCancelBtn", function () { var d = $("skillNewDialog"); if (d) d.close(); });
    bindClick("skillNewCreateBtn", createSkillFromForm);

    var minDlg = $("minSkillsDialog");
    if (minDlg) {
      if ($("minSkillsBtn")) $("minSkillsBtn").onclick = function () {
        if (!minDlg.open) minDlg.showModal();
        refreshSkills().then(function () { renderMinSkills(); var box = $("minSkillsList"); if (box) box.scrollTop = 0; });
      };
      if ($("minSkillsCloseBtn")) $("minSkillsCloseBtn").onclick = function () { minDlg.close(); };
      minDlg.addEventListener("cancel", function (e) { e.preventDefault(); minDlg.close(); });
      minDlg.addEventListener("click", function (e) { if (e.target === minDlg) minDlg.close(); });
      if ($("minSkillsRefreshBtn")) $("minSkillsRefreshBtn").onclick = function () { refreshSkills(true); };
      if ($("minSkillsOpenFullBtn")) $("minSkillsOpenFullBtn").onclick = function () {
        minDlg.close();
        setShell("workbench", true, true);
        setPage("skills");
      };
      var minList = $("minSkillsList");
      if (minList) minList.addEventListener("click", function (e) {
        var btn = e.target && e.target.closest ? e.target.closest("button[data-min-skill-act]") : null;
        if (!btn) return;
        var row = btn.closest("[data-min-skill-idx]"); if (!row) return;
        var idx = Number(row.getAttribute("data-min-skill-idx"));
        var skill = skills[idx];
        if (!skill || !skill.hasRecipe) { toast("该技能没有配方"); return; }
        minDlg.close();
        applySkill(skill);
      });
    }
  }


  function hwNum(v) {
    var n = Number(v);
    return (v === null || v === undefined || !isFinite(n)) ? null : n;
  }
  function hwRound1(v) { return Math.round(v * 10) / 10; }
  function setHwMeter(textId, trackId, barId, pct, text) {
    var textEl = $(textId), track = $(trackId), bar = $(barId);
    if (textEl) textEl.textContent = text;
    var p = (pct === null || pct === undefined) ? null : Math.max(0, Math.min(100, pct));
    if (track) track.setAttribute("aria-valuenow", p === null ? "0" : String(Math.round(p)));
    if (bar) {
      bar.style.width = (p === null ? 0 : p) + "%";
      bar.setAttribute("data-lvl", p !== null && p >= 90 ? "hot" : (p !== null && p >= 75 ? "warn" : "ok"));
    }
    return p;
  }
  function renderHardwareEmpty() {
    ["hwGpu", "hwVram", "hwCpu", "hwRam"].forEach(function (id) { var el = $(id); if (el) el.textContent = "--"; });
    ["hwGpuBar", "hwVramBar", "hwCpuBar", "hwRamBar"].forEach(function (id) {
      var el = $(id); if (el) { el.style.width = "0%"; el.setAttribute("data-lvl", "ok"); }
    });
    var dot = $("hwDockDot"); if (dot) dot.className = "hw-dot";
    var mini = $("hwDockMini"); if (mini) mini.textContent = "GPU --";
  }
  function renderHardware(snapshot) {
    if (!snapshot || snapshot.ok === false || (!snapshot.gpu && !snapshot.cpu && !snapshot.ram)) {
      renderHardwareEmpty();
      return;
    }
    var gpu = snapshot.gpu || {};
    var cpu = snapshot.cpu || {};
    var ram = snapshot.ram || {};
    var gpuPct = hwNum(gpu.util);
    var memUsed = hwNum(gpu.memUsedGb);
    var memTotal = hwNum(gpu.memTotalGb);
    var vramPct = (memUsed !== null && memTotal !== null && memTotal > 0)
      ? Math.max(0, Math.min(100, memUsed * 100 / memTotal)) : null;
    var cpuPct = hwNum(cpu.pct);
    var ramPct = hwNum(ram.pct);
    var ramUsed = hwNum(ram.usedGb), ramTotal = hwNum(ram.totalGb);
    if (ramPct === null && ramUsed !== null && ramTotal !== null && ramTotal > 0) {
      ramPct = Math.max(0, Math.min(100, ramUsed * 100 / ramTotal));
    }
    var p1 = setHwMeter("hwGpu", "hwGpuTrack", "hwGpuBar", gpuPct,
      gpuPct === null ? "--" : Math.round(gpuPct) + "%");
    var p2 = setHwMeter("hwVram", "hwVramTrack", "hwVramBar", vramPct,
      (memUsed !== null && memTotal !== null) ? (hwRound1(memUsed) + "/" + hwRound1(memTotal) + "G") : "--");
    var p3 = setHwMeter("hwCpu", "hwCpuTrack", "hwCpuBar", cpuPct,
      cpuPct === null ? "--" : Math.round(cpuPct) + "%");
    var p4 = setHwMeter("hwRam", "hwRamTrack", "hwRamBar", ramPct,
      (ramUsed !== null && ramTotal !== null) ? (hwRound1(ramUsed) + "/" + hwRound1(ramTotal) + "G") : "--");
    var worst = Math.max(p1 === null ? -1 : p1, p2 === null ? -1 : p2, p3 === null ? -1 : p3, p4 === null ? -1 : p4);
    var dot = $("hwDockDot");
    if (dot) dot.className = "hw-dot" + (worst >= 90 ? " is-err" : (worst >= 75 ? " is-warn" : ""));
    var mini = $("hwDockMini");
    if (mini) mini.textContent = "GPU " + (gpuPct === null ? "--" : Math.round(gpuPct) + "%");
    var gpuVal = $("hwGpu");
    if (gpuVal) gpuVal.title = gpu.name ? ("GPU：" + gpu.name) : "GPU 利用率";
    var gpuTrack = $("hwGpuTrack");
    if (gpuTrack && gpu.name) gpuTrack.setAttribute("aria-label", "GPU 利用率（" + gpu.name + "）");
  }
  function pollHardware() {
    if (getShell() !== "workbench" || document.hidden) return Promise.resolve(null);
    var a = lazyApi();
    if (!a || typeof a.hwSnapshot !== "function") return Promise.resolve(null);
    var dev = null;
    var sel = currentEngine === "image" ? $("imgGpu") : $("gpu");
    if (sel && /^\d+$/.test(String(sel.value || ""))) dev = Number(sel.value);
    return a.hwSnapshot(dev).then(function (r) { renderHardware(r); return r; }).catch(function () {
      renderHardwareEmpty(); return null;
    });
  }
  function applyHwDock(collapsed, persist) {
    document.documentElement.setAttribute("data-hw", collapsed ? "collapsed" : "expanded");
    var btn = $("hwDockToggle");
    if (btn) {
      btn.setAttribute("aria-expanded", collapsed ? "false" : "true");
      btn.title = collapsed ? "展开硬件监控" : "折叠硬件监控";
      btn.setAttribute("aria-label", collapsed ? "展开硬件监控" : "折叠硬件监控");
    }
    if (persist) writeUiPref(HW_DOCK_KEY, collapsed ? "1" : "0");
  }
  function restoreHwDock() {
    var saved = readUiPref(HW_DOCK_KEY);
    applyHwDock(saved === "1", false);
  }
  function syncHwLoop() {
    var on = getShell() === "workbench";
    if (on) {
      if (!hwTimer) {
        hwTimer = setInterval(pollHardware, 3000);
        pollHardware();
      }
    } else if (hwTimer) {
      clearInterval(hwTimer); hwTimer = null;
    }
  }

  function bindWorkbenchV380() {
    if ($("worksBtn")) $("worksBtn").onclick = function () { setPage("works"); };
    document.querySelectorAll("#ctxTaskList [data-ctx-task]").forEach(function (b) {
      b.onclick = function () { selectTask(b.getAttribute("data-ctx-task")); };
    });
    document.querySelectorAll("[data-work-filter]").forEach(function (b) {
      b.onclick = function () { setWorksFilter(b.getAttribute("data-work-filter")); };
    });
    if ($("worksSearch")) $("worksSearch").oninput = function () {
      worksQuery = this.value;
      worksRenderKey = "";
      renderWorks();
    };
    if ($("worksFavOnly")) $("worksFavOnly").onchange = function () {
      workFavOnly = !!this.checked;
      worksRenderKey = "";
      renderWorks();
    };
    function refreshWorksClick() {
      refreshQueue().then(function () {
        worksRenderKey = ""; recentWorksKey = ""; assetsKey = ""; minQueueKey = "";
        renderWorksAndStage(); loadAssetModels(); refreshLoraScan(); refreshSkills();
        toast("资产已刷新");
      });
    }
    if ($("worksRefreshBtn")) $("worksRefreshBtn").onclick = refreshWorksClick;
    if ($("ctxWorksRefreshBtn")) $("ctxWorksRefreshBtn").onclick = refreshWorksClick;
    if ($("assetRefsRefreshBtn")) $("assetRefsRefreshBtn").onclick = refreshWorksClick;
    if ($("assetRefsSaveBtn")) $("assetRefsSaveBtn").onclick = saveCurrentRefsToLibrary;
    if ($("assetRefsImportBtn")) $("assetRefsImportBtn").onclick = pickImportRefAssets;
    if ($("assetPromptSaveBtn")) $("assetPromptSaveBtn").onclick = saveCurrentPromptToLibrary;
    function resetAssetsAndRender(e) {
      assetsKey = "";
      renderAssets();
    }
    ["assetRefSearch", "assetRefType", "assetRefCategory"].forEach(function (id) {
      var el = $(id); if (!el) return;
      el.addEventListener("input", resetAssetsAndRender);
      el.addEventListener("change", resetAssetsAndRender);
    });
    ["assetPromptSearch", "assetPromptScope", "assetPromptTask"].forEach(function (id) {
      var el = $(id); if (!el) return;
      el.addEventListener("input", resetAssetsAndRender);
      el.addEventListener("change", resetAssetsAndRender);
    });
    if ($("assetRefsSelectAll")) $("assetRefsSelectAll").onchange = function () {
      var checked = !!this.checked;
      (assetRefView || []).forEach(function (r) {
        if (!r || !r.saved) return;
        if (checked) assetRefSel[String(r.id)] = 1; else delete assetRefSel[String(r.id)];
      });
      assetsKey = "";
      renderAssets();
    };
    if ($("assetRefsDeleteSel")) $("assetRefsDeleteSel").onclick = function () { removeSavedAssetRefs(Object.keys(assetRefSel)); };
    if ($("assetRefsClearAll")) $("assetRefsClearAll").onclick = clearSavedAssetRefs;
    if ($("assetRefsGrid")) {
      $("assetRefsGrid").addEventListener("change", function (e) {
        var t = e.target;
        if (!t || !t.getAttribute) return;
        var checkId = t.getAttribute("data-ref-check");
        if (checkId) {
          if (t.checked) assetRefSel[checkId] = 1; else delete assetRefSel[checkId];
          var card = t.closest ? t.closest(".asset-ref-card") : null;
          if (card) card.classList.toggle("is-selected", !!t.checked);
          syncRefsBulkUI();
          return;
        }
        var catId = t.getAttribute("data-ref-cat");
        if (catId) {
          var ref = (assetLibrary.refs || []).filter(function (r) { return String(r.id) === String(catId); })[0];
          if (!ref) return;
          ref.category = REF_CAT_LABEL.hasOwnProperty(t.value) ? t.value : "other";
          saveAssetLibrary();
          assetsKey = "";
          renderAssets();
          toast("已保存参考素材分类");
          return;
        }
        var noteId = t.getAttribute("data-ref-note");
        if (noteId) {
          var ref2 = (assetLibrary.refs || []).filter(function (r) { return String(r.id) === String(noteId); })[0];
          if (!ref2) return;
          ref2.note = String(t.value || "").trim();
          saveAssetLibrary();
          assetsKey = "";
          toast("已保存参考素材备注");
        }
      });
    }
    if ($("assetRefsImportBtn")) {
      var refsPanel = document.querySelector('#page-works [data-asset-panel="refs"]');
      if (refsPanel) {
        refsPanel.addEventListener("dragover", function (e) {
          if (e.dataTransfer && e.dataTransfer.types && Array.prototype.indexOf.call(e.dataTransfer.types, "Files") >= 0) {
            e.preventDefault();
            try { e.dataTransfer.dropEffect = "copy"; } catch (err) {}
          }
        });
        refsPanel.addEventListener("drop", function (e) {
          var files = e.dataTransfer && e.dataTransfer.files;
          if (!files || !files.length) return;
          e.preventDefault();
          var paths = Array.prototype.map.call(files, function (f) { return String((f && (f.path || f.name)) || ""); }).filter(Boolean);
          if (!paths.length) { toast("无法读取拖入文件的路径"); return; }
          importRefAssets(paths);
        });
      }
    }
    if ($("assetPromptsSelectAll")) $("assetPromptsSelectAll").onchange = function () {
      var checked = !!this.checked;
      (assetPromptView || []).forEach(function (p) {
        if (!p || !p.saved) return;
        if (checked) assetPromptSel[String(p.savedId)] = 1; else delete assetPromptSel[String(p.savedId)];
      });
      assetsKey = "";
      renderAssets();
    };
    if ($("assetPromptsDeleteSel")) $("assetPromptsDeleteSel").onclick = function () { removeSavedPrompts(Object.keys(assetPromptSel)); };
    if ($("assetPromptsClearAll")) $("assetPromptsClearAll").onclick = clearSavedPrompts;
    if ($("assetPromptsList")) {
      $("assetPromptsList").addEventListener("change", function (e) {
        var t = e.target;
        if (!t || !t.getAttribute) return;
        var id = t.getAttribute("data-prompt-check");
        if (!id) return;
        if (t.checked) assetPromptSel[String(id)] = 1; else delete assetPromptSel[String(id)];
        var card = t.closest ? t.closest(".asset-prompt-card") : null;
        if (card) card.classList.toggle("is-selected", !!t.checked);
        syncPromptsBulkUI();
      });
    }
    if ($("assetModelsRefreshBtn")) $("assetModelsRefreshBtn").onclick = function () {
      loadAssetModels(); refreshLoraScan(); refreshSkills(); toast("模型状态已刷新");
    };
    if ($("assetLorasRefreshBtn")) $("assetLorasRefreshBtn").onclick = function () {
      refreshLoraScan(true).then(function () { renderAssets(); });
    };
    document.querySelectorAll("[data-asset-tab]").forEach(function (b) {
      b.onclick = function () { setAssetTab(b.getAttribute("data-asset-tab"), true); };
    });
    var assetPage = $("page-works");
    if (assetPage) assetPage.addEventListener("click", function (e) {
      var btn = e.target && e.target.closest ? e.target.closest("button[data-asset-act]") : null;
      if (!btn) return;
      var act = btn.getAttribute("data-asset-act");
      if (act === "copy-prompt") {
        var idx = Number(btn.getAttribute("data-asset-index"));
        var item = assetPromptsCache[idx];
        if (item) copyTextToClipboard(item.text, "提示词已复制");
        return;
      }
      if (act === "use-prompt") {
        var pidx = Number(btn.getAttribute("data-asset-index"));
        if (assetPromptsCache[pidx]) applyAssetPromptToForm(assetPromptsCache[pidx]);
        return;
      }
      if (act === "remove-prompt") { removeSavedPrompt(btn.getAttribute("data-asset-id")); return; }
      if (act === "use-ref") {
        applyAssetRefToForm(btn.getAttribute("data-asset-kind"), btn.getAttribute("data-asset-path"));
        return;
      }
      if (act === "remove-ref") { removeSavedAssetRef(btn.getAttribute("data-asset-id")); return; }
      if (act === "open-file") { openOutputPath(btn.getAttribute("data-asset-path"), false); return; }
      if (act === "reveal") { openOutputPath(btn.getAttribute("data-asset-path"), true); return; }
      if (act === "use-lora") {
        var lidx = Number(btn.getAttribute("data-asset-index"));
        var lf = loraFiles[lidx];
        if (!lf) { toast("未找到该 LoRA 文件"); return; }
        if (addLoraPath(lf.path, true)) {
          if (currentEngine !== "video") setEngine("video");
          renderAssetLoras();
          toast("已加入视频生成 LoRA：" + pathBaseName(lf.path));
        } else {
          toast("该 LoRA 已在列表中");
        }
        return;
      }
      if (act === "use-skill" || act === "view-skill") {
        var sidx = Number(btn.getAttribute("data-skill-index"));
        var skill = skills[sidx];
        if (!skill) { toast("未找到该技能"); return; }
        if (act === "use-skill") applySkill(skill); else viewSkill(skill);
        return;
      }
      var task = findTaskById(btn.getAttribute("data-work-id"));
      if (!task) { toast("未找到该任务记录"); return; }
      if (act === "load") loadTaskSnapshot(task);
      else if (act === "open") openOutputPath(taskOutput(task), false);
    });
    setAssetTab(readUiPref(ASSET_TAB_KEY) || "works", false);
    document.querySelectorAll("[data-assetpick]").forEach(function (b) {
      b.onclick = function () { openAssetPicker(b.getAttribute("data-assetpick")); };
    });
    function bindAssetPickClick(id, fn) { var el = $(id); if (el) el.onclick = fn; }
    bindAssetPickClick("assetPickCloseBtn", closeAssetPicker);
    bindAssetPickClick("assetPickCancelBtn", closeAssetPicker);
    bindAssetPickClick("assetPickConfirmBtn", confirmAssetPick);
    bindAssetPickClick("assetPickGoImportBtn", function () {
      closeAssetPicker();
      setPage("works");
      setAssetTab("refs", true);
      toast("请在资产中心点「＋ 导入参考素材」添加本地素材");
    });
    if ($("assetPickBody")) $("assetPickBody").addEventListener("click", function (e) {
      var item = e.target && e.target.closest ? e.target.closest("[data-pick-id]") : null;
      if (item) toggleAssetPick(item.getAttribute("data-pick-id"));
    });
    if ($("assetPickDialog")) $("assetPickDialog").addEventListener("cancel", function (e) {
      e.preventDefault(); closeAssetPicker();
    });
    ["recentWorksAllBtn", "imgRecentWorksAllBtn"].forEach(function (id) {
      var el = $(id); if (el) el.onclick = function () { setPage("works"); };
    });
    ["wsLogAllBtn", "imgWsLogAllBtn"].forEach(function (id) {
      var el = $(id); if (el) el.onclick = function () { setPage("logs"); };
    });
    ["stageOpenBtn", "imgStageOpenBtn"].forEach(function (id) {
      var el = $(id); if (el) el.onclick = function () { openOutputPath(stagePaths[id.indexOf("img") === 0 ? "image" : "video"], false); };
    });
    ["stageRevealBtn", "imgStageRevealBtn"].forEach(function (id) {
      var el = $(id); if (el) el.onclick = function () { openOutputPath(stagePaths[id.indexOf("img") === 0 ? "image" : "video"], true); };
    });
    if ($("ctxQueueRefreshBtn")) $("ctxQueueRefreshBtn").onclick = function () {
      refreshQueue().then(function () { toast("队列已刷新"); });
    };
    if ($("ctxQueueClearBtn")) $("ctxQueueClearBtn").onclick = function () {
      if ($("clearFinishedBtn")) $("clearFinishedBtn").click();
    };
    if ($("ctxLogClearBtn")) $("ctxLogClearBtn").onclick = function () {
      if ($("clearLogBtn")) $("clearLogBtn").click();
    };
    ["recentWorksList", "imgRecentWorksList", "worksGrid"].forEach(function (id) {
      var box = $(id); if (!box) return;
      box.addEventListener("click", function (e) {
        var btn = e.target && e.target.closest ? e.target.closest("button[data-work-act]") : null;
        if (!btn) return;
        var act = btn.getAttribute("data-work-act");
        var workId = btn.getAttribute("data-work-id");
        if (act === "fav") {
          if (workFavs[workId]) delete workFavs[workId]; else workFavs[workId] = 1;
          saveWorkFavs();
          worksRenderKey = "";
          renderWorks();
          toast(workFavs[workId] ? "已收藏作品" : "已取消收藏");
          return;
        }
        var task = workById(workId);
        if (!task) { toast("未找到该作品记录"); return; }
        if (act === "del-record") {
          confirmDialog({
            title: "删除作品记录",
            body: "将删除该作品对应的任务历史记录（仅删除队列记录，不删除已输出文件），不可撤销。",
            okText: "删除记录", cancelText: "取消", danger: true, defaultCancel: true
          }).then(function (res) {
            if (!res || !res.accepted) return;
            delete workFavs[workId];
            saveWorkFavs();
            queueAct("del", workId);
            toast("已删除作品记录（输出文件保留）");
          });
          return;
        }
        if (act === "load") loadTaskSnapshot(task);
        else if (act === "open") openOutputPath(taskOutput(task), false);
        else if (act === "reveal") openOutputPath(taskOutput(task), true);
      });
    });
    var hwToggle = $("hwDockToggle");
    if (hwToggle) hwToggle.onclick = function () {
      var collapsed = document.documentElement.getAttribute("data-hw") === "collapsed";
      applyHwDock(!collapsed, true);
    };
    restoreHwDock();
    document.addEventListener("visibilitychange", function () {
      if (!document.hidden && getShell() === "workbench") pollHardware();
    });
    syncHwLoop();
  }


  var pzTarget = null;
  var pzOriginal = "";
  function promptZoomCount() {
    var ta = $("promptZoomText"); if (!ta) return;
    var v = String(ta.value || "");
    var lines = v === "" ? 0 : v.split("\n").length;
    var el = $("promptZoomCount"); if (el) el.textContent = v.length + " 字 · " + lines + " 行";
  }
  function isBlankDblclick(ta, e) {
    if (ta.selectionStart !== ta.selectionEnd) return false;
    var text = String(ta.value || "");
    if (!text) return true;
    try {
      var cs = window.getComputedStyle(ta);
      var px = function (v) { return parseFloat(v) || 0; };
      var padL = px(cs.paddingLeft), padR = px(cs.paddingRight), padT = px(cs.paddingTop);
      var bL = px(cs.borderLeftWidth), bT = px(cs.borderTopWidth);
      var contentW = Math.max(20, ta.clientWidth - padL - padR);
      var mirror = document.createElement("div");
      mirror.style.cssText = "position:fixed;left:-10000px;top:0;visibility:hidden;padding:0;border:0;box-sizing:content-box;white-space:pre-wrap;overflow-wrap:break-word;word-break:break-word;";
      mirror.style.width = contentW + "px";
      mirror.style.fontFamily = cs.fontFamily; mirror.style.fontSize = cs.fontSize;
      mirror.style.fontWeight = cs.fontWeight; mirror.style.lineHeight = cs.lineHeight;
      mirror.style.letterSpacing = cs.letterSpacing;
      mirror.textContent = text;
      document.body.appendChild(mirror);
      var node = mirror.firstChild;
      var pos = Math.max(0, Math.min(text.length, ta.selectionStart));
      var range = document.createRange();
      range.setStart(node, 0); range.setEnd(node, pos);
      var rects = range.getClientRects();
      var line = rects.length ? rects[rects.length - 1] : null;
      var mr = mirror.getBoundingClientRect(), tr = ta.getBoundingClientRect();
      var cx = e.clientX - tr.left - bL - padL + ta.scrollLeft;
      var cy = e.clientY - tr.top - bT - padT + ta.scrollTop;
      var blank;
      if (!line) blank = cy > mr.height + 6;
      else {
        var lr = line.right - mr.left, lt = line.top - mr.top, lb = line.bottom - mr.top;
        blank = (cx > lr + 6) || (cy > lb + 6) || (cy < lt - 6);
      }
      document.body.removeChild(mirror);
      return blank;
    } catch (err) { return true; }
  }
  function openPromptZoom(ta, title) {
    if (!ta) return;
    var dlg = $("promptZoomDialog"); if (!dlg) return;
    pzTarget = ta; pzOriginal = String(ta.value || "");
    $("promptZoomTitle").textContent = (title || "提示词") + " · 放大编辑";
    $("promptZoomText").value = pzOriginal;
    promptZoomCount();
    if (!dlg.open) dlg.showModal();
    setTimeout(function () {
      try {
        var box = $("promptZoomText"); box.focus();
        box.setSelectionRange(0, 0); box.scrollTop = 0;
      } catch (err) {}
    }, 0);
  }
  function closePromptZoom(commit) {
    var dlg = $("promptZoomDialog");
    var ta = pzTarget;
    if (commit && ta) {
      var val = String($("promptZoomText").value || "");
      if (val !== pzOriginal) {
        ta.value = val;
        try { ta.dispatchEvent(new Event("input", { bubbles: true })); }
        catch (err) { if (typeof ta.oninput === "function") ta.oninput(); }
        toast("提示词已更新");
      }
    }
    pzTarget = null; pzOriginal = "";
    if (dlg && dlg.open) dlg.close();
  }
  function bindPromptZoomDialog() {
    var dlg = $("promptZoomDialog"); if (!dlg) return;
    var box = $("promptZoomText");
    box.addEventListener("input", promptZoomCount);
    $("promptZoomOkBtn").onclick = function () { closePromptZoom(true); };
    $("promptZoomCancelBtn").onclick = function () { closePromptZoom(false); };
    $("promptZoomXBtn").onclick = function () { closePromptZoom(false); };
    dlg.addEventListener("cancel", function (e) { e.preventDefault(); closePromptZoom(false); });
    dlg.addEventListener("click", function (e) { if (e.target === dlg) closePromptZoom(false); });
    box.addEventListener("keydown", function (e) {
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); closePromptZoom(true); }
    });
    var ip = $("imgPrompt"), ib = $("imgExpandPromptBtn");
    if (ib) ib.onclick = function () { openPromptZoom(ip, "提示词 -p"); };
    if (ip) ip.addEventListener("dblclick", function (e) {
      if (isBlankDblclick(ip, e)) openPromptZoom(ip, "提示词 -p");
    });
  }


  var appUpdateLast = null;
  var appUpdateChecking = false;
  var appUpdateAutoChecked = false;
  var appUpdateAutoInstall = false;
  var appUpdateAutoApplying = false;
  var appUpdateNoticeVersion = "";
  function appUpdateNoticePhase() { return (appUpdateLast && appUpdateLast.phase) || "idle"; }
  function appUpdateNoticeActive() {
    var p = appUpdateNoticePhase();
    return appUpdateAutoInstall && (p === "downloading" || p === "verifying" || p === "ready" || p === "applying");
  }
  function appUpdateUpdateDot(s) {
    var dot = $("tbUpdateDot"); if (!dot) return;
    var show = !!(s && s.hasUpdate && s.latestVersion && s.phase !== "up_to_date" && s.phase !== "idle");
    dot.hidden = !show;
    if (show) dot.title = "发现新版本 " + s.latestVersion;
  }
  function appUpdateNoticeResetButtons(disabled) {
    ["appUpdateNoticeCancelBtn", "appUpdateNoticeManualBtn", "appUpdateNoticeAutoBtn", "appUpdateNoticeCloseBtn"].forEach(function (id) {
      var el = $(id); if (el) el.disabled = !!disabled;
    });
  }
  function showAppUpdateNotice(s) {
    var dlg = $("appUpdateNoticeDialog"); if (!dlg || !s || !s.hasUpdate) return;
    if (appUpdateNoticeVersion === (s.latestVersion || "")) return;
    if (dlg.open) return;
    appUpdateNoticeVersion = s.latestVersion || "";
    appUpdateAutoInstall = false;
    appUpdateAutoApplying = false;
    $("appUpdateNoticeTitle").textContent = "发现新版本 " + (s.latestVersion || "");
    $("appUpdateNoticeVersions").textContent = "当前版本 " + (s.currentVersion || "") + " → 最新版本 " + (s.latestVersion || "");
    $("appUpdateNoticeSource").textContent = "更新来源：" + (s.sourceLabel || "GitHub") + " · 默认使用 GitHub Releases，失败时自动回退 CNB Releases";
    var st = $("appUpdateNoticeStatus"); if (st) { st.hidden = true; st.textContent = ""; }
    var pr = $("appUpdateNoticeProgress"); if (pr) pr.hidden = true;
    var bar = $("appUpdateNoticeBar"); if (bar) bar.style.width = "0%";
    var autoBtn = $("appUpdateNoticeAutoBtn"); if (autoBtn) autoBtn.textContent = "自动更新";
    appUpdateNoticeResetButtons(false);
    dlg.showModal();
  }
  function appUpdateNoticeApplyAuto() {
    var b = api(); if (!b || typeof b.appUpdateApply !== "function") return;
    appUpdateAutoApplying = true;
    b.appUpdateApply().then(function (r) {
      if (r && r.state) appUpdateSetSnapshot(r.state);
      if (!r || !r.ok) {
        appUpdateAutoApplying = false;
        appUpdateAutoInstall = false;
        var st = $("appUpdateNoticeStatus");
        if (st) { st.hidden = false; st.textContent = "应用更新失败：" + ((r && r.errors) || ["未知错误"]).join("；"); }
        appUpdateNoticeResetButtons(false);
        toast(((r && r.errors) || ["应用更新失败"]).join("；"));
      }
    }).catch(function () {
      appUpdateAutoApplying = false;
      appUpdateAutoInstall = false;
      var st = $("appUpdateNoticeStatus");
      if (st) { st.hidden = false; st.textContent = "应用更新失败，请重试或手动下载。"; }
      appUpdateNoticeResetButtons(false);
    });
  }
  function appUpdateNoticeUpdate(s) {
    var dlg = $("appUpdateNoticeDialog");
    if (!dlg || !dlg.open) return;
    var phase = s.phase || "idle";
    var st = $("appUpdateNoticeStatus"), pr = $("appUpdateNoticeProgress"), bar = $("appUpdateNoticeBar");
    var autoBtn = $("appUpdateNoticeAutoBtn");
    if (appUpdateAutoInstall) {
      var autoBusy = phase === "downloading" || phase === "verifying" || phase === "ready" || phase === "applying";
      appUpdateNoticeResetButtons(autoBusy || phase === "checking");
      if (autoBtn) autoBtn.textContent = phase === "error" ? "重试自动更新" : "自动更新";
      if (st) st.hidden = false;
      if (pr) pr.hidden = !(phase === "downloading" || phase === "verifying" || phase === "ready" || phase === "applying");
      if (bar) bar.style.width = Math.max(0, Math.min(100, Number(s.progress || 0))) + "%";
      if (phase === "downloading") {
        var total = Number(s.assetSize || 0), got = Number(s.downloaded || 0), pct = Number(s.progress || 0);
        if (st) st.textContent = "正在下载更新" + (pct > 0 ? " " + pct + "%" : "") + (total > 0 ? "（" + (got / 1048576).toFixed(2) + " / " + (total / 1048576).toFixed(2) + " MB）" : "…");
      } else if (phase === "verifying") {
        if (st) st.textContent = "正在校验更新文件…";
      } else if (phase === "ready") {
        if (st) st.textContent = "下载完成，正在准备自动安装…";
        if (!appUpdateAutoApplying) appUpdateNoticeApplyAuto();
      } else if (phase === "applying") {
        if (st) st.textContent = "正在退出并应用更新，程序即将自动重启…";
      } else if (phase === "error") {
        appUpdateAutoInstall = false;
        appUpdateNoticeResetButtons(false);
        if (st) st.textContent = "更新失败：" + (s.error || s.message || "未知错误");
      }
      return;
    }
    if (phase === "applying") {
      appUpdateNoticeResetButtons(true);
      if (st) { st.hidden = false; st.textContent = "正在退出并应用更新，程序即将自动重启…"; }
    } else if (phase === "error") {
      appUpdateNoticeResetButtons(false);
      if (st) { st.hidden = false; st.textContent = "更新失败：" + (s.error || s.message || "未知错误"); }
      if (autoBtn) autoBtn.textContent = "自动更新";
    }
  }
  function appUpdateNoticeStartAuto() {
    var b = api();
    if (!b || typeof b.appUpdateDownload !== "function") { toast("当前版本不支持自动更新"); return; }
    appUpdateAutoInstall = true;
    appUpdateAutoApplying = false;
    var st = $("appUpdateNoticeStatus"), pr = $("appUpdateNoticeProgress");
    if (st) { st.hidden = false; st.textContent = "正在准备下载更新…"; }
    if (pr) pr.hidden = false;
    appUpdateNoticeResetButtons(true);
    var autoBtn = $("appUpdateNoticeAutoBtn"); if (autoBtn) autoBtn.textContent = "自动更新中…";
    b.appUpdateDownload().then(function (r) {
      if (r && r.state) {
        appUpdateSetSnapshot(r.state);
        if (r.state.phase === "downloading" || r.state.phase === "verifying" || r.state.phase === "ready") return;
      }
      if (!r || !r.ok) {
        appUpdateAutoInstall = false;
        appUpdateNoticeResetButtons(false);
        if (st) { st.hidden = false; st.textContent = "启动下载失败：" + ((r && r.errors) || ["未知错误"]).join("；"); }
        if (autoBtn) autoBtn.textContent = "重试自动更新";
        toast(((r && r.errors) || ["启动下载失败"]).join("；"));
      }
    }).catch(function () {
      appUpdateAutoInstall = false;
      appUpdateNoticeResetButtons(false);
      if (st) { st.hidden = false; st.textContent = "启动下载失败，请重试或手动下载。"; }
      toast("启动下载失败");
    });
  }
  function appUpdateNoticeManual() {
    var s = appUpdateLast || {};
    var url = s.htmlUrl || s.githubReleasesUrl || "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/latest";
    var dlg = $("appUpdateNoticeDialog"); if (dlg && dlg.open) dlg.close();
    var b = api();
    if (b && typeof b.openOutput === "function") {
      b.openOutput(url, false).then(function (r) {
        if (!r || !r.ok) {
          try { window.open(url, "_blank", "noopener"); } catch (e) {}
          toast(((r && r.errors) || ["打开下载链接失败"]).join("；"));
        }
      }).catch(function () { try { window.open(url, "_blank", "noopener"); } catch (e) {} });
    } else {
      try { window.open(url, "_blank", "noopener"); } catch (e) {}
    }
  }
  function appUpdateSetSnapshot(st) {
    appUpdateLast = st || appUpdateLast || {};
    var s = appUpdateLast || {};
    appUpdateUpdateDot(s);
    appUpdateNoticeUpdate(s);
    if (!$("aboutAppUpdateCard")) return;
    var phase = s.phase || "idle";
    var status = $("appUpdateStatus");
    var checkBtn = $("appUpdateCheckBtn");
    var dlBtn = $("appUpdateDownloadBtn");
    var applyBtn = $("appUpdateApplyBtn");
    var prog = $("appUpdateProgress");
    var bar = $("appUpdateBar");
    var actions = $("appUpdateActions");
    var txt = s.message || "";
    if (phase === "idle") txt = "尚未检查更新";
    else if (phase === "checking") txt = "正在检查更新…";
    else if (phase === "available") txt = "发现新版本 " + (s.latestVersion || "") + "（来源：" + (s.sourceLabel || "GitHub") + "）";
    else if (phase === "up_to_date") txt = "当前已是最新版本 " + (s.latestVersion || s.currentVersion || "") + "（来源：" + (s.sourceLabel || "GitHub") + "）";
    else if (phase === "downloading") {
      var total = Number(s.assetSize || 0), got = Number(s.downloaded || 0), pct = Number(s.progress || 0);
      txt = "正在下载更新" + (pct > 0 ? " " + pct + "%" : "") + (total > 0 ? "（" + (got / 1048576).toFixed(2) + " / " + (total / 1048576).toFixed(2) + " MB）" : "…");
    } else if (phase === "verifying") txt = "正在校验更新文件…";
    else if (phase === "ready") txt = "更新 " + (s.latestVersion || "") + " 已就绪，点击「重启并更新」后生效";
    else if (phase === "applying") txt = "正在退出并应用更新…";
    else if (phase === "error") txt = "更新失败：" + (s.error || s.message || "未知错误");
    if (status) { status.textContent = txt || "尚未检查更新"; status.title = s.error || s.message || ""; }
    var busy = phase === "checking" || phase === "downloading" || phase === "verifying" || phase === "applying";
    if (checkBtn) { checkBtn.disabled = busy; checkBtn.textContent = phase === "checking" ? "检查中…" : "检查更新"; }
    if (prog) {
      prog.hidden = !(phase === "downloading" || phase === "verifying" || phase === "ready" || phase === "applying");
      if (bar) bar.style.width = Math.max(0, Math.min(100, Number(s.progress || 0))) + "%";
    }
    var showDl = !!(s.hasUpdate && (phase === "available" || (phase === "error" && s.latestVersion && s.tagName)));
    var showApply = phase === "ready";
    if (dlBtn) { dlBtn.hidden = !showDl; dlBtn.disabled = busy; dlBtn.textContent = phase === "error" ? "重新下载" : "下载并安装"; }
    if (applyBtn) { applyBtn.hidden = !showApply; applyBtn.disabled = phase === "applying"; }
    if (actions) actions.hidden = !(showDl || showApply);
  }
  function appUpdateRefresh() {
    var b = api(); if (!b || typeof b.appUpdateStatus !== "function") return Promise.resolve(null);
    return b.appUpdateStatus().then(function (r) {
      if (r && r.ok && r.state) appUpdateSetSnapshot(r.state);
      return r && r.state;
    }).catch(function () { return null; });
  }
  function appUpdateRunCheck(opts) {
    var silent = !!(opts && opts.silent);
    var startup = !!(opts && opts.startup);
    var b = api();
    if (!b || typeof b.appUpdateCheck !== "function") {
      if (!silent) toast("当前版本不支持在线更新");
      return Promise.resolve();
    }
    if (appUpdateChecking) return Promise.resolve();
    appUpdateChecking = true;
    var prev = appUpdateLast || {};
    appUpdateSetSnapshot(Object.assign({}, prev, { phase: "checking" }));
    return b.appUpdateCheck().then(function (r) {
      appUpdateChecking = false;
      var next = (r && r.state) ? r.state : Object.assign({}, prev, { phase: "idle" });
      appUpdateSetSnapshot(next);
      if (!r || !r.ok) {
        if (!silent) toast(((r && r.errors) || ["检查更新失败"]).join("；"));
        return;
      }
      if (startup && next.hasUpdate && next.phase !== "up_to_date") showAppUpdateNotice(next);
    }).catch(function (e) {
      appUpdateChecking = false;
      appUpdateSetSnapshot(Object.assign({}, prev, { phase: "error", error: String((e && e.message) || e || "检查更新失败") }));
      if (!silent) toast("检查更新失败");
    });
  }
  function bindAppUpdateUi() {
    var checkBtn = $("appUpdateCheckBtn"), dlBtn = $("appUpdateDownloadBtn"), applyBtn = $("appUpdateApplyBtn");
    if (checkBtn) checkBtn.onclick = function () { appUpdateRunCheck(); };
    if (dlBtn) dlBtn.onclick = function () {
      var b = api(); if (!b || typeof b.appUpdateDownload !== "function") return;
      dlBtn.disabled = true;
      b.appUpdateDownload().then(function (r) {
        if (r && r.state) appUpdateSetSnapshot(r.state);
        if (!r || !r.ok) {
          toast(((r && r.errors) || ["启动下载失败"]).join("；"));
          dlBtn.disabled = false;
          appUpdateRefresh();
        } else {
          appUpdateRefresh();
        }
      }).catch(function () { dlBtn.disabled = false; toast("启动下载失败"); });
    };
    if (applyBtn) applyBtn.onclick = function () {
      var b = api(); if (!b || typeof b.appUpdateApply !== "function") return;
      applyBtn.disabled = true;
      b.appUpdateApply().then(function (r) {
        if (r && r.state) appUpdateSetSnapshot(r.state);
        if (!r || !r.ok) {
          applyBtn.disabled = false;
          toast(((r && r.errors) || ["应用更新失败"]).join("；"));
          appUpdateRefresh();
        }
      }).catch(function () { applyBtn.disabled = false; toast("应用更新失败"); });
    };
    var noticeDlg = $("appUpdateNoticeDialog");
    var noticeAuto = $("appUpdateNoticeAutoBtn"), noticeManual = $("appUpdateNoticeManualBtn");
    var noticeCancel = $("appUpdateNoticeCancelBtn"), noticeClose = $("appUpdateNoticeCloseBtn");
    if (noticeAuto) noticeAuto.onclick = function () { appUpdateNoticeStartAuto(); };
    if (noticeManual) noticeManual.onclick = function () { appUpdateNoticeManual(); };
    if (noticeCancel) noticeCancel.onclick = function () { if (!appUpdateNoticeActive() && noticeDlg && noticeDlg.open) noticeDlg.close(); };
    if (noticeClose) noticeClose.onclick = function () { if (!appUpdateNoticeActive() && noticeDlg && noticeDlg.open) noticeDlg.close(); };
    if (noticeDlg) {
      noticeDlg.addEventListener("cancel", function (e) { if (appUpdateNoticeActive()) e.preventDefault(); });
      noticeDlg.addEventListener("click", function (e) { if (e.target === noticeDlg && !appUpdateNoticeActive()) noticeDlg.close(); });
    }
    return {
      onOpen: function () {
        if (!appUpdateAutoChecked) {
          appUpdateAutoChecked = true;
          appUpdateRunCheck();
        } else {
          appUpdateRefresh();
        }
      }
    };
  }

  function init() {

    normalize(); renderAll();
    var a = lazyApi();
    bindModelTabs(); bindImage(); renderImageAll(); setEngine("video");
    refreshEngineStatus("video"); refreshEngineStatus("image");


    var themeSeg = $("themeSeg");
    var themeButtons = themeSeg ? themeSeg.querySelectorAll("button[data-theme]") : [];
    function applyTheme(t) {
      var want = (t === "light" || t === "dark" || t === "system") ? t : "system";
      document.documentElement.setAttribute("data-theme", want);
      themeButtons.forEach(function (b) {
        var on = b.getAttribute("data-theme") === want;
        b.setAttribute("aria-checked", on ? "true" : "false");
        b.classList.toggle("active", on);
      });
      saveTheme(want);
    }
    themeButtons.forEach(function (b) {
      b.onclick = function () { applyTheme(b.getAttribute("data-theme")); };
    });
    bindRadioNav(themeSeg, "data-theme", function (v) { applyTheme(v); });
    applyTheme(getSavedTheme("system"));

    bindShellUi();
    bindPromptZoomDialog();
    document.documentElement.setAttribute("data-window-backdrop", "off");
    bindWindowBackdrop();

    layoutVersionBadge();
    window.addEventListener("resize", layoutVersionBadge);
    if (document.fonts && document.fonts.ready && document.fonts.ready.then) {
      document.fonts.ready.then(layoutVersionBadge);
    }


    $("winMinBtn").onclick = function () { a.winMinimize(); };
    $("winMaxBtn").onclick = function () { a.winToggleMaximize(); };
    $("winCloseBtn").onclick = function () { openCloseConfirm("", trayAvailable); };
    a.winState().then(function (s) { if (s && s.ok) applyWindowState(s); }).catch(function () {});
    a.getAppInfo().then(function (info) {
      if (!info || !info.ok) return;
      ["tbAppName", "aboutName"].forEach(function (id) {
        var el = $(id); if (el) el.textContent = info.title;
      });
      ["tbAppVersion", "aboutVersion", "aboutDialogVersion"].forEach(function (id) {
        var el = $(id); if (el) el.textContent = info.version;
      });
      layoutVersionBadge();
      document.title = info.title + " " + info.version;
    }).catch(function () {});
    bindConfirmDialog();
    bindCloseConfirmDialog();
    bindFileBrowser();
    bindQueue();
    bindMinQueue();
    bindSkills();
    try { refreshSkills(); refreshLoraScan(); } catch (e) {  }
    bindAllRunErrorFlash();
    syncButtons();
    tryRestoreDispatch();

    document.querySelectorAll(".tab").forEach(function (b) {
      b.onclick = function () { state.mode = b.dataset.mode; normalize(); renderAll(); };
    });
    bind("output", "output");
    var durationInput = $("duration");
    durationInput.oninput = function () {
      state.duration = this.value;
      syncDurationMirror();
      schedulePreview();
    };


    $("size").oninput = function () {
      state.size = this.value;
      renderSizeControls();
      schedulePreview();
    };
    $("sizePreset").onchange = function () {
      if (this.value === "custom") return;
      var wh = parseSize(this.value);
      if (wh) applySize(wh.w, wh.h);
    };

    $("sizeW").oninput = function () { alignCustomVideoSize("w", false); };
    $("sizeH").oninput = function () { alignCustomVideoSize("h", false); };
    $("sizeW").onchange = function () { alignCustomVideoSize("w", true); };
    $("sizeH").onchange = function () { alignCustomVideoSize("h", true); };
    document.querySelectorAll("#sizeRatioRow button[data-ratio]").forEach(function (b) {
      b.onclick = function () {
        var p = this.getAttribute("data-ratio").split(":");
        applyRatio(parseInt(p[0], 10), parseInt(p[1], 10));
      };
    });
    bind("scheduler", "scheduler"); bind("seed", "seed"); bind("gpu", "gpu", "onchange"); bind("modelDir", "modelDir");
    $("lastImage").onchange = function () { state.lastImage = this.value; normalize(); renderAll(); };
    bind("commonRefAudio", "commonRefAudio");
    bind("referenceShortEdge", "referenceShortEdge"); bind("referenceVideoShortEdge", "referenceVideoShortEdge");
    bind("bakeType", "bakeModulations", "onchange"); bind("roughMode", "roughMode", "onchange");
    bind("kvCacheMib", "kvCacheMib"); bind("ramBudget", "ramBudget"); bind("vramBudget", "vramBudget");
    bind("estimateMemory", "estimateMemory", "onchange");


    $("sharedPrompt").onchange = function () { state.sharedPrompt = this.checked; renderAll(); };

    $("addPromptBtn").onclick = function () { state.prompts.push(""); normalize(); renderAll(); };
    $("addKeyframeBtn").onclick = function () { pickInto(state.keyframes, -1, "image", true); };
    $("addRefImageBtn").onclick = function () { pickInto(state.refImages, -1, "image", true); };
    $("addRefVideoBtn").onclick = function () { pickInto(state.refVideos, -1, "video", true); };
    $("addRefAudioBtn").onclick = function () { pickInto(state.refAudios, -1, "audio", true); };
    $("addLoraBtn").onclick = function () { state.loras.push({ path: "", scale: "1" }); renderAll(); };
    if ($("loraQuickRefreshBtn")) $("loraQuickRefreshBtn").onclick = function () { refreshLoraScan(true); };
    if ($("loraQuick")) $("loraQuick").onchange = function () {
      var idx = Number(this.value);
      if (this.value === "" || !isFinite(idx) || idx < 0 || idx >= loraFiles.length) { this.value = ""; return; }
      addLoraPath(loraFiles[idx].path);
      this.value = "";
    };
    $("pickLastBtn").onclick = function () { pickSingle("lastImage", "image"); };
    $("pickCommonAudioBtn").onclick = function () { pickSingle("commonRefAudio", "audio"); };
    $("clearLastBtn").onclick = function () { state.lastImage = ""; normalize(); renderAll(); };
    $("clearCommonAudioBtn").onclick = function () { state.commonRefAudio = ""; normalize(); renderAll(); };
    $("pickOutputBtn").onclick = function () { pickSaveJS(state.output || "output.webm").then(function (r) { if (r.ok) { state.output = r.path; renderAll(); } }); };
    $("pickModelBtn").onclick = function () { pickFolderJS().then(function (r) { if (r.ok) { state.modelDir = r.path; renderAll(); } }); };
    $("pickCliBtn").onclick = function () { pickCliJS().then(function (r) { if (r.ok) { $("cliPath").textContent = r.path; toast(r.exists ? "已更换 CLI" : "注意：CLI 文件不存在"); refreshCliInfo(currentEngine); if (vulkanRetry) vulkanRetry(currentEngine); } else if (r.errors) { toast(r.errors.join("；")); } }); };

    $("runBtn").onclick = function () { runOrSubmit("video"); };
    if ($("wbQueueVideoBtn")) $("wbQueueVideoBtn").onclick = function () { submitToQueue("video"); };
    $("estimateBtn").onclick = function () { doRun(true, "video"); };
    $("stopBtn").onclick = function () {
      stopRequested = true;
      a.stopProcess().then(function (r) { toast(r.ok ? "已发送停止请求" : (r.errors || ["停止失败"]).join("；")); });
    };
    $("copyBtn").onclick = function () {
      var txt = $("cmdPreview").textContent || "";
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(txt).then(function () { toast("命令已复制"); }).catch(fallback);
      } else fallback();
      function fallback() {
        var ta = document.createElement("textarea"); ta.value = txt; document.body.appendChild(ta); ta.select();
        try { document.execCommand("copy"); toast("命令已复制"); } catch (e) { toast("复制失败，请手动选择"); }
        ta.remove();
      }
    };
    $("cmdPreview").addEventListener("contextmenu", function (e) { e.preventDefault(); $("copyBtn").click(); });
    $("clearLogBtn").onclick = function () { clearLogViews(); };

    $("helpBtn").onclick = function () {
      $("helpText").textContent = "加载中…";
      $("helpDialog").showModal();
      a.showHelp().then(function (r) { $("helpText").textContent = r.text || "(无输出)"; });
    };
    $("closeHelpBtn").onclick = function () { $("helpDialog").close(); };


    var configDlg = $("configDialog");
    if (configDlg) {
      $("configBtn").onclick = function () { if (!configDlg.open) configDlg.showModal(); };
      if ($("openConfigBtn")) $("openConfigBtn").onclick = function () { if (!configDlg.open) configDlg.showModal(); };
      $("closeConfigBtn").onclick = function () { configDlg.close(); };
      configDlg.addEventListener("click", function (e) { if (e.target === configDlg) configDlg.close(); });
      configDlg.addEventListener("cancel", function (e) { e.preventDefault(); configDlg.close(); });
    }
    if ($("logBtn")) $("logBtn").onclick = function () { setPage("logs"); };
    if ($("openHelpBtn")) $("openHelpBtn").onclick = function () { $("helpBtn").click(); };


    $("videoHelpBtn").onclick = function () { showEngineHelp("video"); };
    $("videoCheckBtn").onclick = function () { checkEngineNow("video"); };
    $("videoManageBtn").onclick = function () { openUpdateDialog("video"); };


    var aboutDlg = $("aboutDialog");
    var aboutUpdateUi = bindAppUpdateUi();
    $("tbAppVersion").onclick = function () {
      if (!aboutDlg.open) {
        aboutDlg.showModal();
        aboutUpdateUi.onOpen();
      }
    };
    if ($("settingsAppUpdateBtn")) $("settingsAppUpdateBtn").onclick = function () { $("tbAppVersion").click(); };
    $("closeAboutBtn").onclick = function () { aboutDlg.close(); };


    Array.prototype.forEach.call(document.querySelectorAll("#aboutDialog .about-link"), function (link) {
      link.addEventListener("click", function (e) {
        var href = String(link.getAttribute("href") || "").trim();
        if (!/^https?:\/\//i.test(href)) return;
        e.preventDefault();
        e.stopPropagation();
        openOutputPath(href, false);
      });
      link.addEventListener("auxclick", function (e) {
        if (e.button !== 1) return;
        var href = String(link.getAttribute("href") || "").trim();
        if (!/^https?:\/\//i.test(href)) return;
        e.preventDefault();
        openOutputPath(href, false);
      });
    });
    aboutDlg.addEventListener("click", function (e) {
      if (e.target === aboutDlg) aboutDlg.close();
    });
    aboutDlg.addEventListener("cancel", function () { aboutDlg.close(); });

    $("saveCfgBtn").onclick = function () { a.saveConfig(clone(state)).then(function (r) { toast(r.ok ? ("已保存到 " + r.path) : (r.errors || ["保存失败"]).join("；")); }); };
    $("loadCfgBtn").onclick = function () { a.loadConfig().then(function (r) { if (!r.ok) { toast((r.errors || ["加载失败"]).join("；")); return; } state = mergeLoadedConfig(r.config); normalize(); renderAll(); toast("配置已加载"); }); };
    $("resetBtn").onclick = function () { state = clone(DEFAULT); normalize(); renderAll(); toast("已恢复默认"); };


    $("updateBtn").onclick = function () { openUpdateDialog("video"); };
    $("clearTasksBtn").onclick = function () { a_clearFinished(); };

    ["engVideoCheckBtn", "engImageCheckBtn"].forEach(function (id) {
      var engine = id === "engVideoCheckBtn" ? "video" : "image";
      $(id).onclick = function () { checkEngine(engine); };
    });

    ["engVideoProgramBtn", "engImageProgramBtn"].forEach(function (id) {
      var engine = id === "engVideoProgramBtn" ? "video" : "image";
      $(id).onclick = function () { downloadEngineProgram(engine); };
    });
    $("engImageSetManualBtn").onclick = function () {
      a.setManualVersion($("engImageManualVersion").value).then(function (r) {
        toast(r.ok ? "已记录程序版本" : (r.errors || ["保存失败"]).join("；"));
        loadAllEngines();
      });
    };
    $("engImageDownloadBtn").onclick = function () { downloadEngineModels("image"); };
    $("closePromptBtn").onclick = function () {
      $("promptDialog").close(); upd.active = false; setTimeout(showNextPrompt, 120);
    };


    $("promptDialog").addEventListener("cancel", function (e) {
      e.preventDefault();
      $("promptDialog").close();
      upd.active = false;
      setTimeout(showNextPrompt, 120);
    });

    var concurrentSel = $("dlConcurrentSelect");
    if (concurrentSel) concurrentSel.onchange = function () {
      a.setMaxConcurrent(Number(this.value)).then(function (r) {
        toast(r.ok ? ("已设置并行下载数：" + r.maxConcurrent)
                   : ((r.errors || ["设置失败"]).join("；")));
        if (r.ok) refreshUpdate();
      });
    };

    $("updateSource").onchange = function () { setGlobalSource(this.value); };


    var ghUrl = $("ghMirrorUrl");
    if (ghUrl) {
      ghUrl.oninput = function () { validateMirrorInput(); };
      ghUrl.onchange = function () { validateMirrorInput(); };
    }
    var ghMode = $("ghMirrorMode");
    if (ghMode) ghMode.onchange = function () { validateMirrorInput(); };
    var ghEnabled = $("ghMirrorEnabled");
    if (ghEnabled) ghEnabled.onchange = function () { validateMirrorInput(); };
    var ghApply = $("ghMirrorApplyBtn");
    if (ghApply) ghApply.onclick = function () {
      var urlEl = $("ghMirrorUrl");
      var raw = urlEl ? urlEl.value : "";
      if (raw && !validateMirrorInput()) { toast("地址格式不正确，未保存"); return; }
      saveGithubMirror();
    };

    $("checkNowBtn").onclick = function () { checkAllEngines(); };
    ["wfT2va", "wfFl2va", "wfRef2va", "wfVideoRef", "wfFull"].forEach(function (id) {
      $(id).onchange = syncWorkflows;
    });
    $("downloadModelsBtn").onclick = function () {
      if (modelIsCurrent(upd.engines.video)) { toast("模型已安装且已是最新，无需重复下载"); return; }
      a.enqueueDownload("model", "").then(function (r) {
        toast(r.ok ? "模型下载已加入队列" : (r.errors || ["无法开始下载"]).join("；"));
        refreshUpdate();
      });
    };
    $("setManualBtn").onclick = function () {
      a.setManualVersion($("manualVersion").value).then(function (r) {
        toast(r.ok ? "已记录程序版本" : (r.errors || ["保存失败"]).join("；"));
        refreshUpdate();
      });
    };
    $("clearSnoozeBtn").onclick = function () {
      a.clearSnooze("program").then(function () { return a.clearSnooze("model"); })
        .then(function () { toast("已清除延后提醒"); refreshUpdate(); });
    };
    $("clearIgnoreBtn").onclick = function () {
      a.clearIgnore("program").then(function () { return a.clearIgnore("model"); })
        .then(function () { toast("已清除忽略列表"); refreshUpdate(); });
    };
    $("verifySha256").onchange = function () {
      a.setVerifySha256(this.checked).then(function (r) {
        toast(r && r.ok ? (r.verifySha256 ? "已开启完整性校验" : "已跳过完整性校验")
          : ((r && r.errors) || ["保存失败"]).join("；"));
        refreshUpdate();
      });
    };
    ["keepOldAll", "keepOldOne", "keepOldNone"].forEach(function (id) {
      $(id).onchange = function () {
        if (!this.checked) return;
        a.setKeepOldVersions(this.value).then(function (r) {
          toast(r && r.ok ? "已设置：" + ({
            all: "全部保留（默认，关闭清理）", one: "保留最近一个版本",
            none: "不保留旧版本"
          }[r.keepOldVersions] || "") + "，下次启动时执行"
            : ((r && r.errors) || ["保存失败"]).join("；"));
          refreshUpdate();
        });
      };
    });
    $("locProgramBtn").onclick = function () { locationFlow("program"); };
    $("locModelBtn").onclick = function () { locationFlow("model"); };


    refreshCliInfo(currentEngine);


    var vulkanLoaded = {};
    var nativeVulkanLoaded = null;
    var VULKAN_TARGETS = {
      video: { id: "gpu", allowCpu: true },
      image: { id: "imgGpu", allowCpu: true }
    };
    function applyVulkanOptions(selectId, result, allowCpu, isNative) {
      var el = $(selectId); if (!el) return;
      var devices = (result && result.devices) || [];
      if (!devices.length) return;
      var current = el.value;
      var kindLabel = { discrete: "独显", integrated: "集显", cpu: "CPU 设备", other: "设备" };

      var suffix = isNative ? " · 预显示，下载引擎后自动校准" : "";
      var options = [{ value: "", label: "自动（不传 -g）" }];
      devices.forEach(function (d) {
        options.push({
          value: String(d.index),
          label: (kindLabel[d.kind] || "设备") + "：" + d.name + "（索引 " + d.index + "）" + suffix
        });
      });
      if (allowCpu && result.cpuAvailable) {
        options.push({ value: "-1", label: "CPU 模式（-1，较慢）" });
      }
      el.innerHTML = "";
      options.forEach(function (entry) {
        var option = document.createElement("option");
        option.value = entry.value;
        option.textContent = entry.label;
        el.appendChild(option);
      });
      var stillValid = options.some(function (entry) { return entry.value === current; });
      el.value = stillValid ? current : "";
    }


    function logVulkanSourceMismatch(engine, nativeResult, cliResult) {
      var nd = (nativeResult && nativeResult.devices) || [];
      var cd = (cliResult && cliResult.devices) || [];
      var diffs = [];
      var max = Math.max(nd.length, cd.length);
      for (var i = 0; i < max; i++) {
        var n = nd[i] ? (nd[i].index + ":" + nd[i].name) : "<none>";
        var c = cd[i] ? (cd[i].index + ":" + cd[i].name) : "<none>";
        if (n !== c) diffs.push("#" + i + " native=" + n + " cli=" + c);
      }
      var msg = diffs.length
        ? "vulkan:source:mismatch engine=" + engine + " use=cli " + diffs.join(" | ")
        : "vulkan:source:verified engine=" + engine + " native=cli (index,name 逐项一致)";
      var bridge = api();
      if (bridge && typeof bridge.uiLog === "function") {
        try { bridge.uiLog(msg).catch(function () {}); } catch (e) {  }
      }
    }
    function applyNativePreFill() {
      if (!nativeVulkanLoaded || !nativeVulkanLoaded.ok || !(nativeVulkanLoaded.devices || []).length) return;
      Object.keys(VULKAN_TARGETS).forEach(function (engine) {
        var target = VULKAN_TARGETS[engine];

        if (vulkanLoaded[engine]) return;
        applyVulkanOptions(target.id, nativeVulkanLoaded, target.allowCpu, true);
      });
    }
    function loadVulkanDevices(engine, selectId, allowCpu) {
      if (vulkanLoaded[engine]) {
        applyVulkanOptions(selectId, vulkanLoaded[engine], allowCpu, false);
        return;
      }
      var bridge = api();
      if (!bridge) return;

      if (typeof bridge.listNativeVulkanDevices === "function") {
        if (nativeVulkanLoaded) {
          applyNativePreFill();
        } else {
          bridge.listNativeVulkanDevices().then(function (native) {
            nativeVulkanLoaded = native || { ok: false, devices: [] };
            applyNativePreFill();
          }).catch(function () { nativeVulkanLoaded = { ok: false, devices: [] }; });
        }
      }

      if (typeof bridge.listVulkanDevices !== "function") return;
      bridge.listVulkanDevices(engine).then(function (result) {
        if (!result || !result.ok || !(result.devices || []).length) return;
        if (nativeVulkanLoaded && nativeVulkanLoaded.ok && (nativeVulkanLoaded.devices || []).length) {
          logVulkanSourceMismatch(engine, nativeVulkanLoaded, result);
        }
        vulkanLoaded[engine] = result;
        applyVulkanOptions(selectId, result, allowCpu, false);
      }).catch(function () {  });
    }

    function retryVulkanDevices(engine) {
      var target = VULKAN_TARGETS[engine]; if (!target) return;
      var bridge = api(); if (!bridge) return;
      delete vulkanLoaded[engine];
      if (typeof bridge.getCliInfo === "function") {
        bridge.getCliInfo(engine).then(function (info) {
          if (info && info.ok && info.exists) {
            loadVulkanDevices(engine, target.id, target.allowCpu);
          }
        }).catch(function () {  });
      } else {
        loadVulkanDevices(engine, target.id, target.allowCpu);
      }
    }
    vulkanRetry = retryVulkanDevices;
    loadVulkanDevices("video", "gpu", true);
    loadVulkanDevices("image", "imgGpu", true);

    setInterval(function () {
      var aa = api(); if (!aa) return;
      aa.pollLogs().then(function (r) {
        if (!r) return;
        if (r.running === true) rpEnsureVisible();
        if (typeof r.trayAvailable === "boolean") trayAvailable = r.trayAvailable;
        var hasQueueMeta = Object.prototype.hasOwnProperty.call(r, "queueController");
        if (hasQueueMeta) queueBackendDriven = r.queueController === "backend";
        if (r.lines && r.lines.length) {
          var box = $("logArea");
          var wsBoxes = [$("wsLogArea"), $("imgWsLogArea")].filter(function (el) { return !!el; });
          wsBoxes.forEach(function (wb) {
            if (wb.textContent === "暂无日志") wb.textContent = "";
          });
          r.lines.forEach(function (pair) {
            var cls = "log-" + (pair[0] || "o"), text = pair[1] || "";
            var d = document.createElement("div"); d.className = cls; d.textContent = text;
            box.appendChild(d);
            wsBoxes.forEach(function (wb) {
              var wd = document.createElement("div"); wd.className = cls; wd.textContent = text;
              wb.appendChild(wd);
            });
          });

          while (box.childNodes.length > 2000) box.removeChild(box.firstChild);
          box.scrollTop = box.scrollHeight;
          wsBoxes.forEach(function (wb) {
            while (wb.childNodes.length > 200) wb.removeChild(wb.firstChild);
            wb.scrollTop = wb.scrollHeight;
          });
          var lc = $("ctxLogCount"); if (lc) lc.textContent = String(box.childNodes.length);
          rpPushLines(r.lines);
        }
        var results = (Array.isArray(r.results)) ? r.results : (r.result ? [r.result] : []);
        if (queueBackendDriven) {
          if (r.queueOutcome) {
            var qo = r.queueOutcome;
            recordEngineResult(String(qo.engine || "video"), { code: Number(qo.code) }, String(qo.reason || ""));
            if (String(qo.reason || "") === "dispatch_failed") {
              toast("队列任务启动失败：" + String(qo.error || "派发失败"));
            }
          }
          var lastResult = results.length ? results[results.length - 1] : null;
          var finishedEngine = activeTaskEngine || rpEngine;
          if (lastResult) {
            $("statusText").textContent = "结束 · 退出码 " + lastResult.code + " · 耗时 " + lastResult.elapsed + " s";
            toast("执行结束：退出码 " + lastResult.code + "，耗时 " + lastResult.elapsed + " 秒");
            rpFinish(lastResult);
            updatePreview();
            if (!r.queueOutcome) {
              var idleReason = stopRequested ? "stopped" : (Number(lastResult.code) === 0 ? "success" : "failed");
              recordEngineResult(finishedEngine, lastResult, idleReason);
            }
            stopRequested = false;
          }
          var active = r.queueActive || null;
          var prevRunning = running;
          var prevId = String(activeTaskId || "");
          var prevEngine = String(activeTaskEngine || "");
          var nextId = active ? String(active.id || "") : "";
          var nextEngine = active ? String(active.engine || "video") : "";
          if (active) {
            running = true;
            activeTaskId = nextId;
            activeTaskEngine = nextEngine;
            if (!prevRunning || prevId !== nextId) {
              $("statusText").textContent = "队列中任务已启动";
              rpShowStart(activeTaskEngine);
              uiLog("queue:backend:active id=" + activeTaskId + " engine=" + activeTaskEngine);
            }
          } else if (r.running === true) {
            running = true;
            if (prevId && prevId !== nextId) activeTaskId = null;
          } else {
            running = false;
            activeTaskId = null;
            activeTaskEngine = "";
          }
          if (prevRunning !== running || prevId !== String(activeTaskId || "") || prevEngine !== String(activeTaskEngine || "")) syncButtons();
          var activeChanged = (nextId !== prevId) || (!!nextId && nextEngine !== prevEngine);
          maybeRefreshQueue(!!(lastResult || r.queueOutcome || activeChanged));
        } else if (r.result) {
          var result = r.result;
          var finishedEngineLegacy = activeTaskEngine || rpEngine;
          var fromQueue = !!activeTaskId;
          running = false; syncButtons();
          $("statusText").textContent = "结束 · 退出码 " + result.code + " · 耗时 " + result.elapsed + " s";
          toast("执行结束：退出码 " + result.code + "，耗时 " + result.elapsed + " 秒");
          rpFinish(result);
          updatePreview();
          if (!fromQueue) {
            var idleReasonLegacy = stopRequested ? "stopped" : (Number(result.code) === 0 ? "success" : "failed");
            recordEngineResult(finishedEngineLegacy, result, idleReasonLegacy);
            stopRequested = false;
          }
          dispatchIfIdle(result);
        }
        if (hasQueueMeta) maybeRefreshQueue(false);
        else refreshQueue();

        var aboutEl = $("aboutDialog");
        var noticeEl = $("appUpdateNoticeDialog");
        var upPhase = (appUpdateLast && appUpdateLast.phase) || "";
        var upActive = upPhase === "downloading" || upPhase === "verifying" || upPhase === "checking" || upPhase === "applying";
        if (appUpdateLast && upActive && ((aboutEl && aboutEl.open) || (noticeEl && noticeEl.open))) {
          appUpdateRefresh();
        }
      }).catch(function () {});
    }, 120);
    pollUpdate();
    setInterval(pollUpdate, 120);

    var apiWasReady = !!api();


    var startupUpdateChecked = false;
    function ensureStartupAppUpdateCheck() {
      if (startupUpdateChecked) return;
      var b = api();
      if (!b || typeof b.appUpdateCheck !== "function") return;
      startupUpdateChecked = true;
      appUpdateAutoChecked = true;
      appUpdateRunCheck({ silent: true, startup: true });
    }
    var vulkanProbeAttempted = false;
    function ensureVulkanProbe() {
      if (vulkanProbeAttempted || !api()) return;
      vulkanProbeAttempted = true;
      loadVulkanDevices("video", "gpu", true);
      loadVulkanDevices("image", "imgGpu", true);
      }
    ensureStartupAppUpdateCheck();
    setInterval(function () {
      var ready = !!api();
      if (ready && !apiWasReady) {
        apiWasReady = true; updatePreview(); pollUpdate();
        tryRestoreDispatch();
        ensureVulkanProbe();
        ensureStartupAppUpdateCheck();
      } else if (!ready) {
        apiWasReady = false;
      }
    }, 200);
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
})();
