# mac-html-review

로컬 `.html` 파일을 WKWebView 로 열고, 렌더링된 DOM 요소를 클릭(영역 지정)해 댓글을 다는 macOS 용 Rust 모듈이다.
다시 열면 같은 요소에 댓글이 복원되고, 대상 요소가 DOM 에서 사라지면(동적 렌더링 포함) 핀을 숨기고 댓글 목록에
**대상 요소 없음** 으로 표시한다. 모듈은 [mac-module-shell](../mac-module-shell/docs/module-contract.md) 의 모듈 계약을 따른다.

## iPhone 웹 피스

Peace Piece 보드의 **둘러보기**에 이 저장소의 GitHub 주소를 등록해 설치할 수 있습니다. `piece.json`의 `ios.web.entryPoint`는 `web/index.html`을 가리킵니다.

상단의 **파일**과 **댓글** 버튼으로 문서 양쪽 패널을 열고 닫습니다. 화면이 좁으면 패널이 미리보기 위로 열리고, 화면이 넓으면 문서와 나란히 표시됩니다. **파일 열기…**에서 HTML 파일을 여러 개 선택할 수 있습니다. **새 댓글**을 누르고 미리보기에서 요소를 탭하면 하단에 입력창이 열립니다. 댓글은 해당 보드의 웹 저장소에 저장되며, 목록의 **보기**를 누르면 해당 요소로 이동합니다. 미리보기는 HTML 본문과 인라인 스타일을 표시하며 문서의 스크립트와 외부 리소스 실행을 차단합니다.

피스 설정의 **선택한 요소 강조**는 선택한 요소의 테두리를 표시합니다. **대상이 없는 댓글 표시**를 끄면 열린 문서에서 대상을 찾을 수 없는 댓글이 목록에서 숨겨집니다. 두 설정은 기본적으로 켜져 있으며, 변경 즉시 열린 문서에 적용됩니다.

## 구성

| 크레이트 | 역할 | AppKit |
| --- | --- | --- |
| `crates/module-api` | 모듈 계약(`module-contract.md`)의 Rust 코드 블록을 그대로 옮긴 임시 크레이트. 셸 저장소에 정식 크레이트가 생기면 의존만 바꾼다. | 없음 |
| `crates/module-host` | 셸 코어 대역: 등록 선언 검증, `modules/<ModuleId>/` 설정 범위(`FileSettings`·`MemorySettings`), 활성화 ID 를 고정한 결과 통로, 보드 `piece.json` 해석·검증(`piece`). | 없음 |
| `crates/html-review` | 기능 라이브러리. `HtmlReviewFactory`/`HtmlReviewModule`, 댓글 모델(SitePing 레코드 형식), `CommentStore`(sidecar·앱 데이터), 뷰 상태 `HtmlReviewViewState`. | 없음 |
| `crates/html-review-webview` | 뷰 어댑터. WKWebView + 위젯 IIFE·브리지 JS 주입 + `WKScriptMessageHandler` + 3단 배치(파일·웹뷰·댓글, 너비 조절·접기). | macOS |
| `crates/html-review-harness` | 셸이 없을 때 계약대로 모듈을 띄우는 최소 호스트(바이너리). | macOS |
| `crates/peace-piece-runtime` | 보드의 피스 실행 인터페이스(C ABI `cdylib`). 태그 릴리스로 배포하고, 보드가 받지 못하면 소스에서 빌드한다. | macOS |

저장소 루트의 `piece.json` 은 현재 보드(Swift 프로토타입)의 [피스 저장소 선언](../mac-module-shell/docs/module-contract.md#피스-저장소-선언)이다.
`id` 는 `ModuleId` 와, `title` 은 `ModuleDescriptor.title` 과 같아야 한다(테스트가 확인).
macOS와 iPhone은 `piece.json` 최상위의 `version`(`0.0.0` 형식)을 공유한다. 보드는 원격 기본 브랜치의 버전이 설치 버전보다 높을 때만 업데이트하므로,
어느 플랫폼에서든 배포할 변경이 있으면 이 값을 올린다. macOS 실행 파일은 두 선언을 함께 둔다([실행 파일 배포](../mac-module-shell/docs/module-contract.md#실행-파일-배포)).

- `runtimeRelease.asset`(`piece-runtime.dylib`): 보드가 먼저 `v<version>` 태그 GitHub 릴리스에서 이 자산을 받는다.
  설치하는 Mac 에 Rust 가 없어도 된다. 릴리스는 `.github/workflows/piece-release.yml`(셸 `templates/piece-release.yml`
  복사본)이 만든다: `piece.json` 의 `version` 에 `v` 를 붙인 태그를 push 하면 macOS 러너에서
  `cargo build --locked --lib --release --target aarch64-apple-darwin` 으로 빌드해 필수 함수를 검사하고 올린다.
  보드는 기본 브랜치의 버전으로 릴리스를 찾으므로, **버전을 올린 커밋을 main 에 push 한 뒤 같은 태그를 push** 한다.
  태그 릴리스가 올라가기 전에 업데이트하면 보드는 소스 빌드로 대신한다.
- `runtimeBuild.manifestPath`(`crates/peace-piece-runtime/Cargo.toml`): 릴리스를 받지 못했을 때의 우회로. 보드가 검증한
  커밋의 소스를 풀어 같은 명령으로 빌드하고 로컬 서명한다. 이때만 Rust·Cargo 가 필요하다.

그래서 `Cargo.lock` 을 함께 커밋해야 하고, 실행 파일은 저장소에 두지 않는다(자세한 내용은 `crates/peace-piece-runtime/README.md`).

### 사이드바와 피스 설정(`presentation`)

보드가 표현하는 것만 둔다([사이드바와 피스 설정](../mac-module-shell/docs/module-contract.md#사이드바와-피스-설정)).

| 필드 | 값 | 저장 |
| --- | --- | --- |
| `presentation.sidebar.icon` | `doc.text.magnifyingglass`(SF Symbols, `SIDEBAR_ICON`) | 선언 |
| `presentation.sidebar.visibleByDefault` | `true`. 선언했으므로 보드 설정에 **사이드바에 표시** 스위치가 생긴다 | 스위치 값은 보드가 소유 |
| `presentation.settings[]` | 모듈 설정 토글 3개(`storeBesideFile`·`showMissingTargets`·`showDomTree`), 키·제목·기본값은 `ModuleDescriptor.settings` 와 같다 | `settings/modules/mac-html-review/<key>` 에 `true`/`false` |

`module_host::piece` 가 보드 규칙(`PieceManifest.isValid`, `PieceToggle.isValid`: 키 금지 문자 `/ \ : NUL`·`.`·`..`·255바이트,
대소문자 무시 중복, 공백 제목, 버전 세 숫자)을 그대로 검사하고, 테스트가 `piece.json` 의 `presentation` 이
모듈 선언에서 만든 값(`cargo run -p html-review-piece-runtime --bin piece-presentation` 출력)과 같은지 확인한다.
사이드바 표시 이름·색, 텍스트·선택 설정은 보드 계약에 없어 두지 않는다(셸 쪽 확장이 필요하다).

페이지 안에서는 포크한 [SitePing](https://github.com/s12171934/siteping) 위젯이 댓글 UI 와 앵커 생성·복원을 맡는다.
네트워크와 `localStorage` 는 쓰지 않는다. 브리지(`assets/bridge.js`)가 페이지 안에서 `SitepingStore` 를 구현해 변경마다
스냅샷을 네이티브로 보내고, 위젯의 `markers:status` 이벤트를 앵커 상태 보고로 보낸다.

### 화면 구성

```text
좌측: 파일              │ 가운데: WKWebView │ 우측: 댓글
 폴더 선택…·새로고침    │                   │  새 댓글·핀 숨기기·DOM 트리
 폴더 이름·경로·상태    │                   │  현재 파일·댓글 수·저장 위치
 HTML 파일 목록         │                   │  필터·검색
 (● 열린 파일,          │                   │  댓글 목록 ┬ 위아래 분할(끌어서 조절)
  댓글 n · 대상 없음 m) │                   │  DOM 트리  ┘ (켰을 때만)
```

위젯의 플로팅 버튼(FAB)과 상세 패널은 끄고(`showFab: false`, `showPanel: false`), 조작은 모두 웹뷰 밖 네이티브 사이드바에 둔다.
포크 빌드(`feat/trim-2`)에서는 그 둘과 HTTP 클라이언트·진단·다른 로케일을 코드째 지웠다(`THIRD_PARTY_NOTICES.md`).

- **너비 조절**: 두 사이드바 모두 분할선을 끌어 너비를 바꾼다(파일 180–480, 댓글 280–600 pt, 웹뷰는 최소 360 pt).
  창 크기를 바꾸면 웹뷰만 늘고 준다. 분할선을 두 번 클릭하면 그쪽 사이드바가 기본 너비(260·340)로 돌아간다. 웹뷰 위
  막대의 **◧ 파일**·**댓글 ◨** 로 사이드바를 접고 편다. 댓글 목록과 DOM 트리 사이 경계도 끌 수 있고 두 번 클릭하면
  기본 비율(0.55)로 돌아간다. 너비·접힘·비율은 `set-layout` 으로 모듈에 보내 `workspace.json` 에 작업 폴더와 함께 두고
  다음 활성화에 복원한다(작업 상태이므로 설정 범위에 두지 않는다).
  기록하는 것은 사람이 바꾼 값뿐이다: 실제로 옮긴 분할선 쪽 너비(누르기만 했거나 다른 쪽이 함께 바뀐 것은 아님),
  두 번 클릭, 접기 버튼. 창·호스트 크기 변경으로 생긴 너비는 기록하지 않는다.
- **좁은 폭**: 호스트가 주는 폭이 세 칸 최소(180 + 360 + 280)보다 좁으면 사이드바를 최소 너비까지 비례로 줄이고, 그래도
  모자라면 파일 → 댓글 순으로 잠시 접는다(기록하지 않음, 폭이 생기면 기록된 너비로 돌아온다). 잠시 접힌 쪽을 접기 버튼으로
  펴면 그 폭에서는 다시 접지 않는다. 표면의 필수 최소 크기(`fittingSize`)는 360 × 400 pt 다(보드 계약 상한 764 × 572).

- **작업 폴더(좌측)**: **폴더 선택…** 으로 고른 폴더 안의 `.html`/`.htm` 을 하위 폴더까지 상대 경로 순으로 보인다(숨김 항목·
  `node_modules`·링크 폴더 제외, 깊이 12·파일 2000개 상한). 항목을 누르면 가운데에서 연다(`open-file`). 파일별 댓글 수와
  대상 없음 수는 저장 파일에서 읽고, 열린 파일은 지금 값으로 바로 바뀐다. 폴더 변경은 **새로고침**(`refresh-folder`)과
  파일을 바꿔 열 때 다시 훑어 반영한다(FSEvents 감시는 하지 않음). 마지막 폴더는 기능 데이터 폴더의 `workspace.json` 에
  두고 다음 활성화에 복원한다(설정 범위에는 기능 데이터를 두지 않는다).

- **＋ 새 댓글**: 주석 모드를 켜고 끈다(`toggle-annotation`). 페이지에서 Esc 로 끄면 `report-annotation` 으로 버튼도 돌아온다.
  주석 모드에서는 마우스 아래 요소를 댓글 입력 때의 선택 사각형과 같은 모양(강조색 둥근 테두리, 마진·패딩·라벨 없음)으로
  강조하고, 클릭한 그 요소가 앵커가 된다. SVG 안에서도 `rect`·`circle`·`text` 같은 가장 안쪽 요소가 잡힌다. 끌어서 영역을 그리면 그 영역을 담는 가장 안쪽 요소가 앵커가 된다
  (`data-feedback-anchor` 가 붙은 조상보다 안쪽 요소가 먼저다. 키는 앵커에 함께 기록된다). 입력은 댓글 본문만 받는다(유형은 `other` 고정).
- **페이지 우클릭**: 웹뷰 안에서 요소를 우클릭하면 WebKit 기본 메뉴 위쪽에 **이 요소에 댓글 달기** 가 붙는다(텍스트 위에서는 시스템이 「Siri에게 물어보기」를 그 위에 더한다)(주석 모드가
  아니어도 된다). 대상은 포인터 아래 가장 안쪽 요소다(SVG 안쪽 요소 포함, 위젯 요소는 제외). 주석 모드 중이면
  모드를 끝내고 그 요소에 단다. 검사 등 기본 항목은 그대로다. 메뉴가 떠 있는 동안 대상 요소를 같은 모양으로
  강조하고, 메뉴가 닫히면 지운다.
- **텍스트 일부에 댓글**: 페이지에서 텍스트를 드래그로 고르고 그 위를 우클릭하면 메뉴 맨 위에 **선택한 텍스트에 댓글 달기** 가
  붙는다(선택이 텍스트 노드 하나 안일 때만, 요소 경계를 넘으면 붙지 않음). 고른 부분을 페이지에서
  `<span data-feedback-anchor="hr-…">` 로 감싸 그 span 에 댓글을 연다. 댓글을 **저장하면** 원본 HTML 에도 같은 span 을
  넣는다(`wrap-text`, `inline_wrap.rs`: 태그·주석·스크립트를 뺀 텍스트 구간에서 같은 값의 n 번째를 찾아 태그 두 개만 끼움,
  들여쓰기·서식은 그대로). 저장하지 않고 닫으면 페이지의 span 만 푼다. 원본에서 찾지 못하면(스크립트가 만든 글 등) 파일을
  바꾸지 않고 「텍스트 영역 고치기 실패」를 보인다. 그 영역의 댓글이 모두 지워지면(사이드바·페이지 어느 쪽이든) 원본의
  span 을 풀어 원래 텍스트로 되돌린다(이 모듈이 넣은 `hr-` 키, 안에 태그가 더해지지 않은 span 만).
- **확대·축소**: 트랙패드 핀치(두 손가락 두 번 탭 포함)는 화면 배율을 바꾸고, ⌘+ · ⌘- 는 페이지를 다시 배치하는 확대를
  25–300% 단계로 바꾼다. ⌘0 은 둘 다 실제 크기로 되돌린다(Safari 와 같다). 단축키는 웹뷰가 직접 받아 호스트 메뉴가 없어도
  동작하고, 확대 값은 저장하지 않는다(단계 계산: `html-review-webview/src/zoom.rs`).
- **핀 숨기기/표시**: `toggle-markers`. 핀 숫자는 그 요소에 달린 댓글 수다(같은 요소의 핀은 하나로 합침, 답글은 세지 않음).
- **필터·검색**: 전체/대상 있음/대상 없음(개수 표시, `set-comment-filter`)과 검색칸(`set-comment-search`, 본문·답글·대상
  정보, 대소문자 무시, 한글 조합 중에는 확정하지 않음). 둘은 AND 로 묶이고 세션 상태다(저장하지 않음).
- **목록**: 대상 요소의 문서 순서(같은 요소는 작성 시각 순, 대상 요소 없음은 맨 아래). 순서는 페이지가 계산해
  `report-order` 로 보내고 DOM 이 바뀌면 다시 보낸다. 행에 마우스를 올리면 페이지에서 그 요소를 강조하고, 행마다
  보기·해결(다시 열기)·삭제 버튼이 있다.
- **DOM 트리**: 설정 `showDomTree` 로 켜는 사이드바 트리(`toggle-dom-tree`). 위젯 노드는 빼고, 변경은 400 ms 디바운스로
  반영한다. 행에 마우스를 올리면 요소를 같은 모양으로 강조하고, 우클릭 메뉴 **이 요소에 댓글 달기** 로 그 요소에 바로 댓글을 단다.

## 빌드와 테스트

Rust stable(rustup)이 필요하다.

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

## 하네스 실행

```sh
cargo run -p html-review-harness -- fixtures/sample.html
# 댓글을 HTML 옆 sample.html.comments.json 에 저장
cargo run -p html-review-harness -- fixtures/sample.html --store-beside-file
# 설정·앱 데이터 폴더 지정(기본 ~/Library/Application Support/mac-html-review-harness)
cargo run -p html-review-harness -- fixtures/sample.html --data-dir /tmp/review-data
# 파일 없이 작업 폴더만 열기(왼쪽 목록에서 고른다)
cargo run -p html-review-harness -- --folder fixtures
# 보드 기본 창 크기로(좁은 피스 폭 확인)
cargo run -p html-review-harness -- fixtures/sample.html --board-window --activate
```

- 환경변수 `HTML_REVIEW_STORE_BESIDE_FILE=1|0`, `HTML_REVIEW_DATA_DIR=<폴더>` 로도 바꿀 수 있다.
- 저장 방식 옵션은 모듈 설정 `storeBesideFile` 에 기록되고 다음 실행에도 유지된다. 옵션이 없으면 저장된 설정을 쓴다.
- 기본으로 창을 띄워도 앱을 앞으로 가져오지 않는다. 앞으로 가져오려면 `--activate`.
  가려진 창에서는 WebKit 이 그리기를 멈춰 웹뷰가 비어 보인다(캡처할 때는 `--activate`).
- `--board-window` 는 보드 기본 창 크기(960 × 680 pt)로 띄워 좁은 피스 폭을 확인한다. 표준 오류에 모듈의 최소 크기
  (`fittingSize`)를 남긴다.
- 오른쪽 사이드바의 **＋ 새 댓글** → 페이지에서 요소를 클릭하고 내용을 입력해 보낸다. 또는 페이지에서 요소를 우클릭해
  **이 요소에 댓글 달기** 를 고른다.
- 왼쪽 **폴더 선택…** 은 하네스(셸 대역)가 창에 붙은 시트로 `NSOpenPanel` 을 연다.
- 오른쪽 목록의 **보기** 는 해당 댓글의 대상 요소로 스크롤한다. 대상이 없으면 행이 빨간색 **⚠ 대상 요소 없음** 이다.
- 창 왼쪽 열은 **보드 대역**이다. 보드처럼 사이드바 항목(아이콘·제목)과 **피스 설정**(사이드바에 표시 + 토글 3개)만 있다.
  사이드바 표시 값은 보드 소유라 `<data-dir>/board/sidebar-visibility.json` 에, 토글은 모듈 설정 파일에 쓴다.
  보드처럼 모듈에 따로 알리지 않으므로 토글은 모듈이 다음에 설정을 읽을 때(다음 상태 갱신·파일 열기·재실행) 반영된다.
  모듈이 같은 파일을 바꾸면(예: **DOM 트리** 버튼) 스위치도 따라 바뀐다.
  열 머리의 사이드바 아이콘을 누르면 보드 대역 열이 아이콘만 남은 좁은 띠로 접히고(다시 누르면 펼침), 그만큼 모듈 화면이
  넓어진다. 접힘 상태는 하네스 소유라 `<data-dir>/board/layout.json` 에 두고 다음 실행에 복원한다.
- 디버깅: 웹뷰는 `inspectable` 이라 Safari 개발자 메뉴에서 검사할 수 있다. 하네스는 명령·결과·상태를 표준 오류에 남긴다.

## 저장 위치

| 설정 `storeBesideFile` | 위치 | 문서 키 |
| --- | --- | --- |
| `false`(기본) | `<데이터 폴더>/data/documents/<SHA-256(정규화 경로) 앞 32자>.json` | 정규화 경로. 내용 해시는 파일 안 `document.contentHash` 메타데이터 |
| `true` | `<파일>.comments.json`(HTML 옆) | 파일 이름 |

설정 값은 `<데이터 폴더>/settings/modules/mac-html-review/<키>` 에 있다. 설정 범위에는 기능 데이터를 두지 않는다.

## 셸 통합 방법

[mac-module-shell](../mac-module-shell/docs/architecture.md#빌드와-등록) 의 `shell-app` 이 Cargo 의존으로 이 저장소를 포함하는 방법이다.
셸 저장소에는 아직 Rust 셸이 없으므로, 아래에서 "셸" 은 계약 문서가 정한 `shell-app`·`shell-core` 를 뜻한다.

### 1. 의존 추가(리비전 고정)

```toml
# 셸 워크스페이스 Cargo.toml
[dependencies]
html-review = { git = "<이 저장소 주소>", rev = "<커밋>" }
html-review-webview = { git = "<이 저장소 주소>", rev = "<커밋>" }   # AppKit 뷰 어댑터(선택)

# 셸의 module-api 와 이 저장소의 module-api 가 같은 크레이트여야 트레이트 객체가 맞는다.
[patch."<이 저장소 주소>"]
module-api = { path = "crates/module-api" }
```

`crates/module-api` 는 계약 Rust 블록을 그대로 옮긴 임시 사본이다(서식만 rustfmt). 셸에 정식 크레이트가 생기면
위처럼 `[patch]` 로 셸 쪽 하나로 합친다. `html-review` 와 `module-api` 는 AppKit 에 의존하지 않는다.
`module-host` 와 `html-review-harness` 는 셸이 생기기 전까지 쓰는 대역이라 셸이 의존할 필요가 없다.

### 2. 공개 진입점

| 셸이 쓰는 것 | 위치 | 용도 |
| --- | --- | --- |
| `HtmlReviewFactory::new(data_root)` / `HtmlReviewFactory::boxed(data_root)` | `html_review` | 등록 목록에 넣을 `ModuleFactory`. `data_root` 는 셸이 정한 이 모듈 전용 기능 데이터 폴더(앱 데이터 저장소 루트). 설정 범위 `modules/mac-html-review/` 와 겹치지 않게 한다. 생성·`descriptor`·`create` 는 파일·스레드를 만들지 않는다. |
| `MODULE_ID`(`mac-html-review`), `SURFACE_MAIN`(`main`, `Content`) | `html_review` | 표시 키 `(ModuleId, SurfaceId)` |
| `HtmlReviewViewState` | `html_review` | `SurfaceSpec.state_type`. 어댑터가 `downcast_ref` 로 읽는다. |
| `actions::*`, `settings_keys::*` | `html_review` | 명령 ID, 설정 키(`storeBesideFile`, `showMissingTargets`, `showDomTree`, 모두 `Toggle`) |
| `open_file_command(path)` | `html_review` | 파일 선택 UI 에서 고른 경로로 `open-file` 명령을 만든다. 뷰 송신기로 보낸다. |
| `set_folder_command(path)` | `html_review` | 폴더 선택 패널에서 고른 경로로 `set-folder` 명령을 만든다. 뷰 송신기로 보낸다. |
| `view_api::FolderPicker`, `HtmlReviewViewFactory::folder_picker` | `html_review_webview`(macOS) | 셸이 주입하는 폴더 선택기. 셸이 시트로 패널을 열고 고른 경로를 콜백으로 준다. |
| `HtmlReviewViewFactory`, `HtmlReviewSurface` | `html_review_webview`(macOS) | `main` 표면의 AppKit 뷰(좌측 파일 · 가운데 WKWebView · 우측 댓글). `view_api::ModuleViewFactory` 는 계약이 그림으로만 정한 트레이트의 임시 정의라, 셸 정의로 바꿀 때 얇은 감싸개를 둔다. |

### 3. 셸이 할 일

모듈은 아래를 직접 하지 않는다. 계약상 셸 책임이다.

- **등록**: 부팅 때 `descriptor()` 를 검증하고(`module_host::validate_descriptor` 가 같은 규칙의 참고 구현),
  `main` 에 종류(`Content`)·상태 타입이 맞는 뷰 팩터리 하나를 짝짓는다(`module_host::check_view_factories`).
- **설치·활성화**: 켤 때마다 새 `ActivationId` 로 `create → start`. `start` 에 `modules/mac-html-review/` 범위의
  `Settings` 와 `(ModuleId, ActivationId)` 를 고정한 `ResultSink` 를 준다. 끌 때는 통로를 닫고 입력을 끊은 뒤 `stop`.
  정지한 인스턴스는 다시 `start` 하지 않는다(모듈이 거절한다). 같은 팩터리로 다시 켜면 이전 인스턴스의 남은 저장이
  끝난 뒤 새 인스턴스가 파일을 읽는다(메인은 기다리지 않음).
- **사이드바**: `menu_entry = Some(main)` 이므로 활성 상태일 때 사이드바 **HTML 리뷰** 항목을 두고, 선택하면 `main` 을 장착한다.
- **앱 메뉴**: `Binding::Menu(close-file)` 을 활성 상태일 때 앱 메뉴 **파일 닫기** 로 연결하고 `Source::Menu` 로 전달한다.
- **파일 열기 UI**: 계약에는 파일 선택 패널을 여는 `HostEffect` 나 동적 인자를 갖는 메뉴 연결이 없다. 셸(또는 셸이 허용한
  공용 컴포넌트)이 `NSOpenPanel` 로 경로를 받아 `main` 의 뷰 송신기로 `open_file_command(path)` 를 보낸다.
- **폴더 선택 패널**: 어댑터는 창·패널을 만들지 않는다. 셸이 `HtmlReviewViewFactory { folder_picker: Some(..) }` 로
  `FolderPicker`(`view_api`)를 주입한다. 어댑터는 좌측 **폴더 선택…** 을 누를 때 이것을 부르고, 셸은 사용자 동작에 근거해
  공용 창에 붙은 시트로 폴더 패널을 비동기로 연다(메인 루프를 막지 않고 앱을 활성화하지 않는다). 고르면 콜백으로 경로를
  주고, 어댑터가 `set_folder_command(path)`(`set-folder`)를 뷰 송신기로 보낸다. 취소하면 아무것도 보내지 않는다.
  선택기를 주지 않으면 버튼이 꺼진다. 계약에 `Confirm` 처럼 셸이 중개하는 "폴더 선택" 효과가 생기면 그것으로 바꾼다.
- **키보드 탐색**: 공용 창에 `autorecalculatesKeyViewLoop` 를 켜면 좌측 파일 → 웹뷰 → 우측 댓글 순서로 Tab 이 돈다.
- **설정 탭**: 설치된 동안 선언 순서대로 세 스위치를 그리고 `"true"`/`"false"` 로 저장한다. 활성 모듈은 다음 열기
  (`storeBesideFile`)나 다음 화면 갱신(`showMissingTargets`, `showDomTree`) 때 새 값을 읽는다.
- **명령 전달**: 뷰 명령은 장착 시 발급한 송신기로만 받고 `Source::View(main)`·시각을 붙인다. 교체된 뷰,
  `views` 밖 표면, 선언과 다른 인자는 거절한다(`module_host::check_view_command`).
- **효과**: 이 모듈은 `Invalidate(main)` 만 보낸다. 같은 차례의 갱신을 모아 보이는 표면만 다시 그린다.
- **디자인**: 어댑터는 아직 `DesignContext` 를 받지 않는다(계약에 타입이 없음). 셸의 공용 컴포넌트·토큰이 생기면
  어댑터의 글꼴 크기와 상태 색을 그것으로 바꾼다.

## 위젯 갱신

`THIRD_PARTY_NOTICES.md` 의 절차로 포크를 빌드해 `crates/html-review-webview/assets/siteping-widget.global.js` 를 바꾸고
고지의 커밋과 해시를 고친다.
