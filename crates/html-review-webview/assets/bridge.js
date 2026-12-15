// HTML 리뷰 브리지. 문서 끝에서 SitePing 위젯 IIFE 다음에 주입된다.
// - window.__HTML_REVIEW_INIT__ (문서 시작 시 네이티브가 주입): { token, projectName, identity, records }
// - 페이지 안에서 SitepingStore 를 메모리로 구현하고, 변경마다 전체 스냅샷을 네이티브로 보낸다.
// - 포크 위젯의 공개 이벤트 `markers:status` 를 앵커 상태 보고로 보낸다.
// 네트워크(fetch)·localStorage 에 의존하지 않는다.
(function () {
  "use strict";
  var INIT = window.__HTML_REVIEW_INIT__;
  if (!INIT || window.__htmlReview) return;
  var handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.htmlReview;

  function post(action, body) {
    body.token = INIT.token;
    if (!handler) return;
    try {
      handler.postMessage(JSON.stringify({ action: action, payload: JSON.stringify(body) }));
    } catch (e) {
      console.error("[html-review] postMessage 실패", e);
    }
  }

  // ---- 레코드 (SitePing FeedbackRecord). 날짜 필드는 Date 로 되살린다. ----
  function toDate(v) {
    return v == null ? null : v instanceof Date ? v : new Date(v);
  }
  function revive(r) {
    r.createdAt = toDate(r.createdAt);
    r.updatedAt = toDate(r.updatedAt);
    r.resolvedAt = toDate(r.resolvedAt);
    (r.annotations || []).forEach(function (a) { a.createdAt = toDate(a.createdAt); });
    if (!Array.isArray(r.comments)) r.comments = [];
    r.comments.forEach(function (c) { c.createdAt = toDate(c.createdAt); });
    return r;
  }
  // 저장소가 문서 하나에 하나이므로 페이지 범위를 상수로 둔다. 기본값(location.pathname)을 쓰면
  // 파일을 옮기거나 sidecar 와 함께 복사했을 때 기존 댓글이 "다른 페이지" 로 걸러져 마커가 사라진다.
  var SCOPE_URL = "html-review:document";
  var records = (INIT.records || []).map(function (r) {
    r = revive(r);
    r.url = SCOPE_URL;
    return r;
  });
  var seq = 0;
  function genId() {
    seq += 1;
    return "hr-" + Date.now().toString(36) + "-" + seq.toString(36) + "-" + Math.random().toString(36).slice(2, 8);
  }
  function storeError(name, code, message) {
    var e = new Error(message);
    e.name = name;
    e.code = code;
    return e;
  }
  var notFound = function () { return storeError("StoreNotFoundError", "STORE_NOT_FOUND", "Record not found"); };
  function persist() {
    post("sync-comments", { records: records });
  }

  // createCollectionStore(@siteping/core store-helpers) 와 같은 규칙.
  function matches(r, q) {
    return r.projectName === q.projectName &&
      (!q.type || r.type === q.type) &&
      (q.statuses && q.statuses.length > 0 ? q.statuses.indexOf(r.status) >= 0 : !q.status || r.status === q.status) &&
      (!q.url || r.url === q.url) &&
      (!q.urlPattern || r.urlPattern === q.urlPattern) &&
      (!q.search || String(r.message).toLowerCase().indexOf(String(q.search).toLowerCase()) >= 0);
  }
  function positive(v, fallback) {
    return v !== undefined && Number.isFinite(v) ? Math.max(1, Math.floor(v)) : fallback;
  }
  function find(id) {
    for (var i = 0; i < records.length; i++) if (records[i].id === id) return records[i];
    return null;
  }
  function replace(current, next) {
    records = records.map(function (f) { return f === current ? next : f; });
  }

  var store = {
    createFeedbackIfAbsent: function (data) {
      var existing = records.filter(function (f) { return f.clientId === data.clientId; })[0];
      if (existing) return Promise.resolve({ feedback: existing, created: false });
      var id = genId();
      var now = new Date();
      var record = {
        id: id, type: data.type, message: data.message, status: data.status, projectName: data.projectName,
        url: data.url, urlPattern: data.urlPattern == null ? null : data.urlPattern,
        authorName: data.authorName, authorEmail: data.authorEmail, viewport: data.viewport,
        userAgent: data.userAgent, clientId: data.clientId, resolvedAt: null, createdAt: now, updatedAt: now,
        annotations: (data.annotations || []).map(function (a) {
          return {
            id: genId(), feedbackId: id, cssSelector: a.cssSelector, xpath: a.xpath, textSnippet: a.textSnippet,
            elementTag: a.elementTag, elementId: a.elementId == null ? null : a.elementId,
            textPrefix: a.textPrefix, textSuffix: a.textSuffix, fingerprint: a.fingerprint,
            neighborText: a.neighborText, anchorKey: a.anchorKey == null ? null : a.anchorKey,
            xPct: a.xPct, yPct: a.yPct, wPct: a.wPct, hPct: a.hPct, scrollX: a.scrollX, scrollY: a.scrollY,
            viewportW: a.viewportW, viewportH: a.viewportH, devicePixelRatio: a.devicePixelRatio, createdAt: now,
          };
        }),
        comments: [],
        screenshotUrl: data.screenshotDataUrl == null ? null : data.screenshotDataUrl,
        screenshotRegion: data.screenshotRegion == null ? null : data.screenshotRegion,
        diagnostics: data.diagnostics == null ? null : data.diagnostics,
      };
      records = [record].concat(records);
      persist();
      return Promise.resolve({ feedback: record, created: true });
    },
    createFeedback: function (data) {
      return store.createFeedbackIfAbsent(data).then(function (o) {
        if (!o.created) throw storeError("StoreDuplicateError", "STORE_DUPLICATE", "duplicate clientId");
        return o.feedback;
      });
    },
    getFeedbacks: function (q) {
      var list = records.filter(function (r) { return matches(r, q); });
      list.sort(function (a, b) { return b.createdAt.getTime() - a.createdAt.getTime(); });
      var limit = Math.min(positive(q.limit, 50), 100);
      var skip = (positive(q.page, 1) - 1) * limit;
      return Promise.resolve({ feedbacks: list.slice(skip, skip + limit), total: list.length });
    },
    findByClientId: function (clientId) {
      return Promise.resolve(records.filter(function (f) { return f.clientId === clientId; })[0] || null);
    },
    updateFeedback: function (id, data) {
      var current = find(id);
      if (!current) return Promise.reject(notFound());
      var updated = Object.assign({}, current, { status: data.status, resolvedAt: data.resolvedAt, updatedAt: new Date() });
      replace(current, updated);
      persist();
      return Promise.resolve(updated);
    },
    deleteFeedback: function (id) {
      if (!find(id)) return Promise.reject(notFound());
      records = records.filter(function (f) { return f.id !== id; });
      persist();
      return Promise.resolve();
    },
    deleteAllFeedbacks: function (projectName) {
      records = records.filter(function (f) { return f.projectName !== projectName; });
      persist();
      return Promise.resolve();
    },
    verifyProjectOwnership: function (id, projectName) {
      var f = find(id);
      return Promise.resolve(!!f && f.projectName === projectName);
    },
    addCommentIfAbsent: function (feedbackId, data) {
      for (var i = 0; i < records.length; i++) {
        var hit = (records[i].comments || []).filter(function (c) { return c.clientId === data.clientId; })[0];
        if (hit) return Promise.resolve({ comment: hit, created: false });
      }
      var current = find(feedbackId);
      if (!current) return Promise.reject(notFound());
      var comment = {
        id: genId(), feedbackId: feedbackId, body: data.body, authorName: data.authorName,
        authorEmail: data.authorEmail, authorRole: data.authorRole, clientId: data.clientId, createdAt: new Date(),
      };
      replace(current, Object.assign({}, current, { comments: (current.comments || []).concat([comment]) }));
      persist();
      return Promise.resolve({ comment: comment, created: true });
    },
    addComment: function (feedbackId, data) {
      return store.addCommentIfAbsent(feedbackId, data).then(function (o) { return o.comment; });
    },
    deleteComment: function (feedbackId, commentId) {
      var current = find(feedbackId);
      var thread = (current && current.comments) || [];
      if (!current || !thread.some(function (c) { return c.id === commentId; })) return Promise.reject(notFound());
      replace(current, Object.assign({}, current, { comments: thread.filter(function (c) { return c.id !== commentId; }) }));
      persist();
      return Promise.resolve();
    },
  };

  // ---- 선택한 댓글의 대상 요소로 스크롤 ----
  function locate(record) {
    var a = record && record.annotations && record.annotations[0];
    if (!a) return null;
    var el = null;
    try {
      if (a.anchorKey) el = document.querySelector('[data-feedback-anchor="' + CSS.escape(a.anchorKey) + '"]');
      if (!el && a.elementId) el = document.getElementById(a.elementId);
      if (!el && a.cssSelector) el = document.querySelector(a.cssSelector);
    } catch (e) { el = null; }
    return el;
  }
  function select(id) {
    var el = locate(find(id));
    if (!el) return false;
    el.scrollIntoView({ block: "center", behavior: "smooth" });
    var previous = el.style.outline;
    el.style.outline = "3px solid #f59e0b";
    setTimeout(function () { el.style.outline = previous; }, 1500);
    return true;
  }

  function start() {
    if (!window.SitePing || typeof window.SitePing.initSiteping !== "function") {
      console.error("[html-review] SitePing 위젯이 없습니다");
      return;
    }
    var widget = window.SitePing.initSiteping({
      projectName: INIT.projectName,
      store: store,
      forceShow: true,
      locale: "ko",
      // 포크 옵션: data-feedback-anchor 키를 기록한 댓글은 그 키로만 복원한다. 키가 사라지면
      // 비슷한 다른 요소로 옮기지 않고 핀을 숨기며 markers:status 가 missing 을 보고한다.
      strictAnchorKey: true,
      // 핀 조작은 네이티브 사이드바가 맡는다: 플로팅 버튼을 그리지 않고, 새 댓글 모드에서
      // 개발자도구식 요소 강조를 켠다.
      showFab: false,
      elementInspector: true,
      getPageScope: function () { return { url: SCOPE_URL, urlPattern: null }; },
      identity: INIT.identity,
      onError: function (e) { console.error("[html-review] 위젯 오류", e); },
    });
    widget.on("markers:status", function (statuses) {
      post("report-anchors", { statuses: statuses });
    });
    // 주석 모드의 시작·끝(사이드바 버튼, Esc, 입력 팝업 저장·취소 어느 경로든)을 보고해
    // 사이드바 버튼 상태를 맞춘다.
    widget.on("annotation:start", function () {
      post("report-annotation", { active: true });
    });
    widget.on("annotation:end", function () {
      post("report-annotation", { active: false });
    });
    if (INIT.markersVisible === false) widget.setMarkersVisible(false);
    window.__htmlReview = {
      widget: widget,
      store: store,
      select: select,
      records: function () { return records; },
      startAnnotation: function () { return widget.startAnnotation(); },
      cancelAnnotation: function () { widget.cancelAnnotation(); },
      setMarkersVisible: function (visible) { widget.setMarkersVisible(!!visible); },
      openPanel: function () { widget.open(); },
    };
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
})();
