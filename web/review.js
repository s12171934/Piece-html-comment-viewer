"use strict";

const fileInput = document.getElementById("file");
const filename = document.getElementById("document-name");
const preview = document.getElementById("preview");
const scroller = document.getElementById("preview-scroll");
const selection = document.getElementById("selection");
const form = document.getElementById("comment-form");
const input = document.getElementById("comment");
const add = document.getElementById("add-comment");
const status = document.getElementById("comment-status");
const list = document.getElementById("comment-list");
const empty = document.getElementById("no-comments");

let openRequest = 0;
let documentKey = "";
let notes = [];
let selected = null;
let originalOutline = "";
let originalOffset = "";

fileInput.addEventListener("change", async () => {
  const file = fileInput.files[0];
  if (!file) return;
  fileInput.value = "";
  const request = ++openRequest;
  choose(null);
  scroller.hidden = true;
  documentKey = "";
  notes = [];
  renderNotes();
  status.textContent = "";
  if (file.size > 5 * 1024 * 1024) {
    filename.textContent = "5MB 이하의 HTML 파일을 선택하세요.";
    return;
  }
  filename.textContent = "HTML 파일을 여는 중입니다.";
  try {
    const html = await file.text();
    if (request !== openRequest) return;
    documentKey = "html-review:" + JSON.stringify([file.name, file.size, file.lastModified]);
    // The preview can show the document's markup and styles without running its code.
    preview.srcdoc = "<!doctype html><meta charset='utf-8'>"
      + "<meta http-equiv='Content-Security-Policy' content=\"default-src 'none'; "
      + "style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'\">"
      + html;
    scroller.hidden = false;
    filename.textContent = file.name;
    try {
      const saved = JSON.parse(localStorage.getItem(documentKey) ?? "[]");
      if (Array.isArray(saved)) notes = saved.filter(isNote);
    } catch {
      status.textContent = "저장한 댓글을 읽을 수 없습니다.";
    }
    renderNotes();
  } catch {
    if (request === openRequest) filename.textContent = "HTML 파일을 열 수 없습니다.";
  }
});

function isNote(note) {
  return note && Array.isArray(note.path)
    && note.path.every((index) => Number.isInteger(index) && index >= 0)
    && typeof note.label === "string" && typeof note.text === "string";
}

function sizePreview() {
  const documentBody = preview.contentDocument?.body;
  if (scroller.hidden || !documentBody) return;
  const scrollTop = scroller.scrollTop;
  preview.style.height = "0";
  preview.style.height = `${Math.max(scroller.clientHeight, documentBody.scrollHeight)}px`;
  scroller.scrollTop = scrollTop;
}

preview.addEventListener("load", sizePreview);
addEventListener("resize", sizePreview);
scroller.addEventListener("click", (event) => {
  const doc = preview.contentDocument;
  const rect = preview.getBoundingClientRect();
  const target = doc?.elementFromPoint(event.clientX - rect.left, event.clientY - rect.top);
  if (target && doc.body.contains(target)) choose(target);
});

function choose(element) {
  if (selected) {
    selected.style.outline = originalOutline;
    selected.style.outlineOffset = originalOffset;
  }
  selected = element;
  selection.textContent = element
    ? "선택: " + elementLabel(element)
    : "미리보기에서 댓글을 달 요소를 선택하세요.";
  input.disabled = add.disabled = !element;
  if (element) {
    originalOutline = element.style.outline;
    originalOffset = element.style.outlineOffset;
    element.style.outline = "2px solid #2865cf";
    element.style.outlineOffset = "-2px";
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

form.addEventListener("submit", (event) => {
  event.preventDefault();
  const text = input.value.trim();
  if (!selected || !text || !documentKey) return;
  notes.push({ path: elementPath(selected), label: elementLabel(selected), text });
  try {
    localStorage.setItem(documentKey, JSON.stringify(notes));
    status.textContent = "댓글을 저장했습니다.";
  } catch {
    status.textContent = "댓글을 추가했습니다. 이 기기에서는 댓글을 저장할 수 없습니다.";
  }
  input.value = "";
  renderNotes();
});

function renderNotes() {
  empty.hidden = notes.length > 0;
  list.replaceChildren(...notes.map((note) => {
    const row = document.createElement("li");
    const text = document.createElement("p");
    const target = document.createElement("button");
    text.textContent = note.text;
    target.textContent = note.label;
    target.type = "button";
    target.addEventListener("click", () => {
      const element = note.path.reduce((node, index) => node?.children[index], preview.contentDocument?.body);
      if (element) {
        choose(element);
        const frameTop = preview.getBoundingClientRect().top;
        scroller.scrollTop += frameTop + element.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
      }
    });
    row.append(text, target);
    return row;
  }));
}

const main = document.querySelector("main");
const posture = matchMedia("(device-posture: folded)");
function updatePosture() {
  if (window.pieceHalfFolded ?? posture.matches) main.dataset.posture = innerWidth > innerHeight ? "book" : "laptop";
  else delete main.dataset.posture;
  sizePreview();
}
addEventListener("resize", updatePosture);
addEventListener("piece-posture-change", updatePosture);
posture.addEventListener("change", updatePosture);
updatePosture();
