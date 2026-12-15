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

  function postText(action, text) {
    if (!handler) return;
    try {
      handler.postMessage(JSON.stringify({ action: action, payload: text }));
    } catch (e) {
      console.error("[html-review] postMessage 실패", e);
    }
  }
  function post(action, body) {
    body.token = INIT.token;
    postText(action, JSON.stringify(body));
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

  // --- 문서 순서(목록 정렬)와 DOM 트리 ---------------------------------
  var WIDGET = null;
  var orderTimer = null;
  var lastOrderKey = "";
  function scheduleOrder() {
    clearTimeout(orderTimer);
    orderTimer = setTimeout(reportOrder, 250);
  }
  /** 대상 요소의 문서 순서: 같은 요소면 같은 index. 대상이 없는 댓글은 빠진다. */
  function reportOrder() {
    if (!WIDGET) return;
    var pairs = [];
    records.forEach(function (r) {
      var el = WIDGET.anchorElement(r.id);
      if (el) pairs.push({ id: r.id, el: el });
    });
    var elements = [];
    pairs.forEach(function (p) { if (elements.indexOf(p.el) < 0) elements.push(p.el); });
    elements.sort(function (a, b) {
      if (a === b) return 0;
      return a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1;
    });
    var order = pairs.map(function (p) { return { id: p.id, index: elements.indexOf(p.el) }; });
    order.sort(function (a, b) { return a.id < b.id ? -1 : a.id > b.id ? 1 : 0; });
    var key = JSON.stringify(order);
    if (key === lastOrderKey) return;
    lastOrderKey = key;
    post("report-order", { order: order });
  }

  var MAX_NODES = 3000;
  var SKIP_TAGS = { SCRIPT: 1, STYLE: 1, NOSCRIPT: 1, TEMPLATE: 1, "SITEPING-WIDGET": 1, LINK: 1, META: 1 };
  var nodeIds = new WeakMap();
  var nodeRefs = new Map();
  var nextNodeId = 0;
  var domTreeOn = !!INIT.domTree;
  var treeTimer = null;
  var lastTreeKey = "";
  function isChrome(el) {
    return SKIP_TAGS[el.tagName] === 1 || el.id === "siteping-markers" || el.id === "sp-tooltip" ||
      el.getAttribute("data-siteping-ignore") === "true";
  }
  function idOf(el) {
    var id = nodeIds.get(el);
    if (!id) {
      nextNodeId += 1;
      id = "n" + nextNodeId;
      nodeIds.set(el, id);
    }
    nodeRefs.set(id, new WeakRef(el));
    return id;
  }
  function nodeById(id) {
    var ref = nodeRefs.get(id);
    var el = ref && ref.deref();
    return el && el.isConnected ? el : null;
  }
  function serializeTree() {
    var nodes = [];
    var truncated = false;
    nodeRefs = new Map();
    (function walk(el, depth, parent) {
      if (nodes.length >= MAX_NODES) { truncated = true; return; }
      if (isChrome(el)) return;
      var id = idOf(el);
      var text = "";
      if (el.children.length === 0) text = (el.textContent || "").replace(/\s+/g, " ").trim().slice(0, 40);
      var node = {
        id: id, parent: parent, depth: depth, tag: el.tagName.toLowerCase(),
        elementId: el.id || "", classes: Array.prototype.slice.call(el.classList, 0, 3).join("."),
        key: el.getAttribute("data-feedback-anchor") || "", text: text, children: 0,
      };
      nodes.push(node);
      for (var i = 0; i < el.children.length; i++) {
        var before = nodes.length;
        walk(el.children[i], depth + 1, id);
        if (nodes.length > before) node.children += 1;
      }
    })(document.body, 0, "");
    return { nodes: nodes, truncated: truncated };
  }
  function scheduleTree(delay) {
    if (!domTreeOn) return;
    clearTimeout(treeTimer);
    treeTimer = setTimeout(function () {
      var tree = serializeTree();
      var key = JSON.stringify(tree);
      if (key === lastTreeKey) return;
      lastTreeKey = key;
      // 모듈 명령이 아니라 뷰 어댑터가 직접 받는 표시용 데이터(저장하지 않음).
      postText("dom-tree", JSON.stringify({ token: INIT.token, nodes: tree.nodes, truncated: tree.truncated }));
    }, delay);
  }
  function observeDocument() {
    var observer = new MutationObserver(function (list) {
      var relevant = list.some(function (m) {
        var t = m.target.nodeType === 1 ? m.target : m.target.parentElement;
        return t && !(t.closest && t.closest("siteping-widget,#siteping-markers,#sp-tooltip,[data-siteping-ignore=\"true\"]"));
      });
      if (!relevant) return;
      scheduleOrder();
      scheduleTree(400);
    });
    observer.observe(document.body, { childList: true, subtree: true, attributes: true,
      attributeFilter: ["id", "class", "data-feedback-anchor"] });
    if (domTreeOn) scheduleTree(0);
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
      // 목록·해결·삭제는 네이티브 사이드바가 맡는다: 위젯 패널을 띄우지 않는다.
      showPanel: false,
      // 입력 팝업은 댓글 텍스트만 받는다(유형은 "other").
      commentOnly: true,
      // 핀 하나 = 대상 요소 하나, 숫자는 그 요소의 댓글 수.
      pinLabel: "count",
      getPageScope: function () { return { url: SCOPE_URL, urlPattern: null }; },
      identity: INIT.identity,
      onError: function (e) { console.error("[html-review] 위젯 오류", e); },
    });
    widget.on("markers:status", function (statuses) {
      post("report-anchors", { statuses: statuses });
      scheduleOrder();
    });
    // 핀 클릭 → 사이드바 목록 선택.
    document.addEventListener("sp-marker-click", function (e) {
      if (e.detail && e.detail.feedbackId) postText("select-comment", e.detail.feedbackId);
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
    WIDGET = widget;
    observeDocument();
    window.__htmlReview = {
      widget: widget,
      store: store,
      select: select,
      records: function () { return records; },
      startAnnotation: function () { return widget.startAnnotation(); },
      cancelAnnotation: function () { widget.cancelAnnotation(); },
      setMarkersVisible: function (visible) { widget.setMarkersVisible(!!visible); },
      inspectComment: function (id) {
        widget.inspect(id ? widget.anchorElement(id) : null);
      },
      inspectNode: function (id) {
        widget.inspect(id ? nodeById(id) : null);
      },
      commentOnNode: function (id) {
        var el = nodeById(id);
        if (el) widget.commentOn(el);
      },
      setRecords: function (list) {
        records = (list || []).map(function (r) {
          r = revive(r);
          r.url = SCOPE_URL;
          return r;
        });
        widget.refresh();
      },
      setDomTree: function (on) {
        domTreeOn = !!on;
        lastTreeKey = "";
        if (domTreeOn) scheduleTree(0);
      },
    };
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
})();
