"use strict";

const review = document.getElementById("review");
const fileInput = document.getElementById("file");
const filename = document.getElementById("document-name");
const fileList = document.getElementById("file-list");
const noFiles = document.getElementById("no-files");
const documentPane = document.getElementById("document-pane");
const preview = document.getElementById("preview");
const scroller = document.getElementById("preview-scroll");
const previewEmpty = document.getElementById("preview-empty");
const previewLabel = document.getElementById("preview-label");
const newComment = document.getElementById("new-comment");
const selection = document.getElementById("selection");
const form = document.getElementById("comment-form");
const input = document.getElementById("comment");
const status = document.getElementById("review-status");
const list = document.getElementById("comment-list");
const empty = document.getElementById("no-comments");
const count = document.getElementById("comment-count");
const scrim = document.getElementById("pane-scrim");
const paneButtons = Array.from(document.querySelectorAll(".pane-toggle"));
const wideScreen = matchMedia("(min-width: 820px)");
const fold = matchMedia("(device-posture: folded)");

const files = new Map();
const widePanes = new Set(["files", "comments"]);
let activePane = "";
let openRequest = 0;
let documentKey = "";
let notes = [];
let selected = null;
let restoreHighlight = null;
let annotating = false;
let statusTimeout;
let loadNotice = "";
let showMissingTargets = settingEnabled("showMissingTargets");

function settingEnabled(key) {
  const value = window.pieceSettings?.[key];
  return typeof value === "boolean" ? value : true;
}

addEventListener("piece-settings-change", () => {
  updateHighlight();
  const showMissing = settingEnabled("showMissingTargets");
  if (showMissing !== showMissingTargets) {
    showMissingTargets = showMissing;
    renderNotes();
  }
});

function renderPanes() {
  const layout = review.dataset.layout;
  for (const button of paneButtons) {
    const id = button.getAttribute("aria-controls");
    const pane = document.getElementById(id);
    const shown = layout === "wide" ? widePanes.has(id) : id === activePane;
    if (!shown && pane.contains(document.activeElement)) button.focus();
    button.setAttribute("aria-expanded", String(shown));
    pane.hidden = !shown;
  }
  const overlayOpen = layout === "compact" && Boolean(activePane);
  scrim.hidden = !overlayOpen;
  documentPane.inert = overlayOpen;
}

function closeOverlay() {
  if (review.dataset.layout !== "compact" || !activePane) return false;
  activePane = "";
  renderPanes();
  return true;
}

for (const button of paneButtons) {
  button.addEventListener("click", () => {
    const id = button.getAttribute("aria-controls");
    if (review.dataset.layout === "wide") {
      if (!widePanes.delete(id)) widePanes.add(id);
    } else {
      activePane = activePane === id ? "" : id;
    }
    renderPanes();
    if (review.dataset.layout === "compact" && activePane) {
      document.getElementById(activePane).focus();
    }
  });
}
scrim.addEventListener("click", closeOverlay);

function updatePosture() {
  const folded = window.pieceHalfFolded ?? fold.matches;
  const previous = review.dataset.layout;
  const layout = folded ? (innerWidth > innerHeight ? "book" : "laptop")
    : wideScreen.matches ? "wide" : "compact";
  if (layout === previous) return;
  if (folded && (previous === "wide" || previous === "compact" || !previous) && !activePane) {
    activePane = "comments";
  }
  if (!folded && (previous === "book" || previous === "laptop")) activePane = "";
  review.dataset.layout = layout;
  renderPanes();
}

function showStatus(message, temporary = false) {
  clearTimeout(statusTimeout);
  status.textContent = message;
  if (temporary) statusTimeout = setTimeout(() => { status.textContent = ""; }, 2600);
}

for (const button of document.querySelectorAll("[data-open-file]")) {
  button.addEventListener("click", () => fileInput.click());
}

fileInput.addEventListener("change", () => {
  const picked = Array.from(fileInput.files);
  fileInput.value = "";
  if (!picked.length) return;

  let firstKey = "";
  let skipped = false;
  for (const file of picked) {
    if (file.size > 5 * 1024 * 1024) {
      skipped = true;
      continue;
    }
    const key = "html-review:" + JSON.stringify([file.name, file.size, file.lastModified]);
    files.set(key, file);
    firstKey ||= key;
  }
  if (firstKey) {
    openFile(firstKey, skipped ? "5MB가 넘는 HTML 파일은 목록에서 제외했습니다." : "");
  } else {
    closeOverlay();
    showStatus("5MB 이하의 HTML 파일을 선택하세요.");
  }
});

function renderFiles() {
  noFiles.hidden = files.size > 0;
  const focused = fileList.contains(document.activeElement);
  const rows = document.createDocumentFragment();
  for (const [key, file] of files) {
    const row = document.createElement("li");
    const button = document.createElement("button");
    button.type = "button";
    button.className = "file-row";
    button.textContent = file.name;
    if (key === documentKey) button.setAttribute("aria-current", "true");
    button.addEventListener("click", () => openFile(key));
    row.append(button);
    rows.append(row);
  }
  fileList.replaceChildren(rows);
  if (focused) fileList.querySelector('[aria-current="true"]')?.focus();
}

async function openFile(key, notice = "") {
  const file = files.get(key);
  closeOverlay();
  if (key === documentKey && !scroller.hidden) {
    renderFiles();
    if (notice) showStatus(notice, true);
    return;
  }

  const request = ++openRequest;
  loadNotice = notice;
  resetAnnotation();
  filename.textContent = filename.title = file.name;
  documentKey = key;
  previewEmpty.hidden = true;
  scroller.hidden = true;
  newComment.disabled = true;
  notes = [];
  renderFiles();
  renderNotes();
  showStatus("HTML 파일을 여는 중입니다.");
  try {
    const html = await file.text();
    if (request !== openRequest) return;
    // The preview shows the document's markup and styles without running its code.
    preview.srcdoc = "<!doctype html><meta charset='utf-8'>"
      + "<meta http-equiv='Content-Security-Policy' content=\"default-src 'none'; "
      + "style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'\">"
      + `<meta name="html-review-request" content="${request}">` + html;
  } catch {
    if (request !== openRequest) return;
    documentKey = "";
    filename.textContent = filename.title = "HTML 리뷰";
    previewEmpty.hidden = false;
    renderFiles();
    showStatus("HTML 파일을 열 수 없습니다.");
  }
}

preview.addEventListener("load", () => {
  const doc = preview.contentDocument;
  if (doc?.querySelector('meta[name="html-review-request"]')?.content !== String(openRequest)) return;
  scroller.hidden = false;
  scroller.scrollTop = 0;
  newComment.disabled = false;
  showStatus(loadNotice, true);
  try {
    const saved = JSON.parse(localStorage.getItem(documentKey) ?? "[]");
    if (Array.isArray(saved)) notes = saved.filter(isNote);
  } catch {
    showStatus("저장한 댓글을 읽을 수 없습니다.");
  }
  renderNotes();
  sizePreview();
});

function isNote(note) {
  return note && Array.isArray(note.path)
    && note.path.every((index) => Number.isInteger(index) && index >= 0)
    && typeof note.label === "string" && typeof note.text === "string";
}

function sizePreview() {
  const root = preview.contentDocument?.documentElement;
  if (scroller.hidden || !root) return;
  const scrollTop = scroller.scrollTop;
  preview.style.height = "0px";
  preview.style.height = `${Math.max(scroller.clientHeight, root.scrollHeight)}px`;
  scroller.scrollTop = scrollTop;
  if (!form.hidden) revealSelection();
}

new ResizeObserver(sizePreview).observe(scroller);

function setAnnotating(enabled) {
  annotating = enabled;
  documentPane.toggleAttribute("data-annotating", enabled);
  newComment.setAttribute("aria-pressed", String(enabled));
  previewLabel.textContent = enabled ? "댓글을 달 요소를 선택하세요" : "미리보기";
}

function resetAnnotation() {
  setAnnotating(false);
  highlight(null);
  input.value = "";
  form.hidden = true;
  updateViewport();
}

newComment.addEventListener("click", () => {
  if (!form.hidden) {
    input.focus({ preventScroll: true });
    return;
  }
  const start = !annotating;
  resetAnnotation();
  if (start) {
    showStatus("");
    setAnnotating(true);
  }
});

scroller.addEventListener("click", (event) => {
  if (!annotating) return;
  const doc = preview.contentDocument;
  const rect = preview.getBoundingClientRect();
  const target = doc?.elementFromPoint(event.clientX - rect.left, event.clientY - rect.top);
  if (!target || !doc.body?.contains(target)) return;

  setAnnotating(false);
  highlight(target);
  selection.textContent = elementLabel(target);
  form.hidden = false;
  input.focus({ preventScroll: true });
  revealSelection();
});

function highlight(element) {
  selected = element;
  updateHighlight();
}

function updateHighlight() {
  restoreHighlight?.();
  restoreHighlight = null;
  const element = selected;
  if (!element || !settingEnabled("highlightSelection")) return;

  // The preview runs no code, so the saved attribute preserves all of the document's inline styles.
  const style = element.getAttribute("style");
  const highlighted = document.createElement("span").style;
  highlighted.cssText = style ?? "";
  highlighted.setProperty("outline", "2px solid #2865cf", "important");
  highlighted.setProperty("outline-offset", "-2px", "important");
  element.setAttribute("style", highlighted.cssText);
  restoreHighlight = () => {
    if (style === null) element.removeAttribute("style");
    else element.setAttribute("style", style);
  };
}

function revealSelection(center = false) {
  if (!selected) return;
  const rect = selected.getBoundingClientRect();
  const top = scroller.scrollTop;
  if (center || rect.top < top || rect.bottom > top + scroller.clientHeight) {
    const offset = Math.max(8, (scroller.clientHeight - rect.height) / 2);
    scroller.scrollTop = rect.top - offset;
  }
}

function elementLabel(element) {
  const text = element.textContent.trim().replace(/\s+/g, " ").slice(0, 55);
  return text ? element.localName + " · " + text : element.localName;
}

function elementPath(element) {
  const path = [];
  while (element !== preview.contentDocument.body) {
    const parent = element.parentElement;
    path.unshift(Array.from(parent.children).indexOf(element));
    element = parent;
  }
  return path;
}

document.getElementById("cancel-comment").addEventListener("click", () => {
  resetAnnotation();
  newComment.focus();
});

form.addEventListener("submit", (event) => {
  event.preventDefault();
  const text = input.value.trim();
  if (!selected || !text || !documentKey) return;
  notes.push({ path: elementPath(selected), label: elementLabel(selected), text });
  resetAnnotation();
  newComment.focus({ preventScroll: true });
  try {
    localStorage.setItem(documentKey, JSON.stringify(notes));
    showStatus("댓글을 저장했습니다.", true);
  } catch {
    showStatus("댓글을 추가했습니다. 이 기기에서는 댓글을 저장할 수 없습니다.");
  }
  renderNotes();
});

function renderNotes() {
  const body = preview.contentDocument?.body;
  const rows = document.createDocumentFragment();
  for (const note of notes) {
    const element = note.path.reduce((node, index) => node?.children[index], body);
    const hasTarget = element && elementLabel(element) === note.label;
    if (!hasTarget && !showMissingTargets) continue;

    const row = document.createElement("li");
    const text = document.createElement("p");
    const target = document.createElement("p");
    row.className = "comment-row";
    text.className = "comment-body";
    text.textContent = note.text;
    target.className = "comment-target";
    target.textContent = hasTarget ? note.label : `대상 요소 없음 · ${note.label}`;
    row.append(text, target);
    if (hasTarget) {
      const view = document.createElement("button");
      view.className = "button";
      view.type = "button";
      view.textContent = "보기";
      view.setAttribute("aria-label", note.label + " 보기");
      view.addEventListener("click", () => {
        const hadOverlay = closeOverlay();
        resetAnnotation();
        highlight(element);
        if (hadOverlay) scroller.focus({ preventScroll: true });
        requestAnimationFrame(() => revealSelection(true));
      });
      row.append(view);
    }
    rows.append(row);
  }

  const visible = rows.childElementCount;
  empty.hidden = visible > 0;
  if (scroller.hidden) empty.textContent = "HTML 파일을 열면 댓글을 볼 수 있습니다.";
  else empty.textContent = notes.length ? "표시할 댓글이 없습니다." : "아직 댓글이 없습니다.";
  count.hidden = scroller.hidden;
  count.textContent = `${visible}개`;
  list.replaceChildren(rows);
}

function updateViewport() {
  const viewport = window.visualViewport;
  if (form.hidden || !viewport || viewport.scale !== 1) {
    review.style.removeProperty("--workspace-height");
  } else {
    review.style.setProperty("--workspace-height", `${viewport.height}px`);
  }
}

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || event.isComposing) return;
  if (closeOverlay()) return;
  if (annotating || !form.hidden) {
    resetAnnotation();
    newComment.focus();
  }
});

addEventListener("resize", updatePosture);
addEventListener("piece-posture-change", updatePosture);
wideScreen.addEventListener("change", updatePosture);
fold.addEventListener("change", updatePosture);
window.visualViewport?.addEventListener("resize", updateViewport);
updatePosture();
renderNotes();
