# mac-html-review

로컬 `.html` 파일을 WKWebView 로 열고, 렌더링된 DOM 요소를 클릭(영역 지정)해 댓글을 다는 macOS 용 Rust 모듈이다.
다시 열면 같은 요소에 댓글이 복원되고, 대상 요소가 DOM 에서 사라지면(동적 렌더링 포함) 핀을 숨기고 댓글 목록에
**대상 요소 없음** 으로 표시한다. 모듈은 [mac-module-shell](../mac-module-shell/docs/module-contract.md) 의 모듈 계약을 따른다.

## 구성

| 크레이트 | 역할 | AppKit |
| --- | --- | --- |
| `crates/module-api` | 모듈 계약(`module-contract.md`)의 Rust 코드 블록을 그대로 옮긴 임시 크레이트. 셸 저장소에 정식 크레이트가 생기면 의존만 바꾼다. | 없음 |
| `crates/module-host` | 셸 코어 대역: 등록 선언 검증, `modules/<ModuleId>/` 설정 범위(`FileSettings`·`MemorySettings`), 활성화 ID 를 고정한 결과 통로. | 없음 |
| `crates/html-review` | 기능 라이브러리. `HtmlReviewFactory`/`HtmlReviewModule`, 댓글 모델(SitePing 레코드 형식), `CommentStore`(sidecar·앱 데이터), 뷰 상태 `HtmlReviewViewState`. | 없음 |
| `crates/html-review-webview` | 뷰 어댑터. WKWebView + 위젯 IIFE·브리지 JS 주입 + `WKScriptMessageHandler` + 오른쪽 댓글 목록. | macOS |
| `crates/html-review-harness` | 셸이 없을 때 계약대로 모듈을 띄우는 최소 호스트(바이너리). | macOS |

페이지 안에서는 포크한 [SitePing](https://github.com/s12171934/siteping) 위젯이 댓글 UI 와 앵커 생성·복원을 맡는다.
네트워크와 `localStorage` 는 쓰지 않는다. 브리지(`assets/bridge.js`)가 페이지 안에서 `SitepingStore` 를 구현해 변경마다
스냅샷을 네이티브로 보내고, 위젯의 `markers:status` 이벤트를 앵커 상태 보고로 보낸다.

## 빌드와 테스트

Rust stable(rustup)이 필요하다.

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## 하네스 실행

```sh
cargo run -p html-review-harness -- fixtures/sample.html
# 댓글을 HTML 옆 sample.html.comments.json 에 저장
cargo run -p html-review-harness -- fixtures/sample.html --store-beside-file
# 설정·앱 데이터 폴더 지정(기본 ~/Library/Application Support/mac-html-review-harness)
cargo run -p html-review-harness -- fixtures/sample.html --data-dir /tmp/review-data
```

- 환경변수 `HTML_REVIEW_STORE_BESIDE_FILE=1|0`, `HTML_REVIEW_DATA_DIR=<폴더>` 로도 바꿀 수 있다.
- 저장 방식 옵션은 모듈 설정 `storeBesideFile` 에 기록되고 다음 실행에도 유지된다. 옵션이 없으면 저장된 설정을 쓴다.
- 기본으로 창을 띄워도 앱을 앞으로 가져오지 않는다. 앞으로 가져오려면 `--activate`.
- 웹뷰 오른쪽 아래의 SitePing 버튼 → **새 주석 만들기** → 요소 위에 사각형을 그리고 내용을 입력해 보낸다.
- 오른쪽 목록의 **보기** 는 해당 댓글의 대상 요소로 스크롤한다. 대상이 없으면 행이 빨간색 **⚠ 대상 요소 없음** 이다.
- 디버깅: 웹뷰는 `inspectable` 이라 Safari 개발자 메뉴에서 검사할 수 있다. 하네스는 명령·결과·상태를 표준 오류에 남긴다.

## 저장 위치

| 설정 `storeBesideFile` | 위치 | 문서 키 |
| --- | --- | --- |
| `false`(기본) | `<데이터 폴더>/data/documents/<SHA-256(정규화 경로) 앞 32자>.json` | 정규화 경로. 내용 해시는 파일 안 `document.contentHash` 메타데이터 |
| `true` | `<파일>.comments.json`(HTML 옆) | 파일 이름 |

설정 값은 `<데이터 폴더>/settings/modules/mac-html-review/<키>` 에 있다. 설정 범위에는 기능 데이터를 두지 않는다.

## 위젯 갱신

`THIRD_PARTY_NOTICES.md` 의 절차로 포크를 빌드해 `crates/html-review-webview/assets/siteping-widget.global.js` 를 바꾸고
고지의 커밋과 해시를 고친다.
