# 제3자 고지

## SitePing 위젯 (`crates/html-review-webview/assets/siteping-widget.global.js`)

- 원본: https://github.com/siteping/siteping (MIT)
- 사용한 포크: https://github.com/s12171934/siteping
  - 기준 커밋: `c55dd264fc8391a84591f0d020d93ec1a9381e28` (main)
  - 빌드한 커밋: `30704dfd596e45802fdd334ab6ba46bc5b0059c0` (브랜치 `feat/trim-2`,
    `feat/sidebar-controls-trim` → `feat/marker-status` 위)
    추가한 것: 공개 이벤트 `markers:status`, 설정 `strictAnchorKey`, `showFab`, `showPanel`, `commentOnly`,
    `pinLabel`, `elementInspector`(개발자도구식 요소 강조), 인스턴스 메서드 `startAnnotation`·`cancelAnnotation`·
    `setMarkersVisible`·`anchorElement`·`inspect`·`commentOn`.
    걷어낸 것(이 모듈이 쓰지 않는 기능, `feat/trim-2` 에서 코드째 삭제):
    화면 캡처(`screenshot.ts`)와 html2canvas-pro, 패널(목록·상세·스레드·일괄 처리·정렬·통계·내보내기),
    엔드포인트 HTTP 클라이언트와 재시도 큐(이 빌드는 `store` 만 받는다), 진단 수집(콘솔·네트워크),
    단축키, FAB·방사형 메뉴, 한국어·영어 외 로케일(de·es·fr·it·ja·pt·ru)과 쓰지 않는 번역 키.
    `enableScreenshot`·`captureDiagnostics`·`panelActions` 는 경고만 남기고 무시한다.
  - 로컬 패치(아직 포크에 올리지 않음): 위 커밋에 `third_party/siteping/` 의 패치를 순서대로 적용해 빌드했다.
    - `0001-feat-widget-anchor-a-drawn-area-to-the-innermost-ele.patch`: 드래그로 그린 영역의 앵커를
      `data-feedback-anchor` 조상보다 먼저, 영역을 담는 가장 안쪽 요소로 잡는다(`findAnchorElement`, 리프 우선).
      키는 그대로 앵커에 기록된다. 위젯 테스트(`vitest run packages/widget`) 1200개 통과.
    포크에 올리면 그 커밋으로 위 "빌드한 커밋"을 바꾸고 이 항목과 패치 파일을 지운다.
- 빌드: 포크 루트에서 `git am <패치들>` 뒤 `bun install && bun run build` → `packages/widget/dist/index.global.js`
  (`@siteping/widget` 0.12.7, 전역 `SitePing`, bun 1.3.11). 마지막 줄의 `//# sourceMappingURL=` 만 지우고 복사했다.
  패치 없이 빌드하면 이전 복사본(`3699c097…e6da`)과 같은 해시가 나온다.
- 복사본 SHA-256: `0521cfd19898a5e86c022e240dc82f7a7572fd2e8e7fc90bde5f71f1439e544e`

```text
MIT License

Copyright (c) 2025 NeosiaNexus

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### 위젯 번들에 함께 들어간 라이브러리

- 없음. 이전 빌드에 들어 있던 html2canvas-pro 는 이 빌드에서 빠졌다(화면 캡처 기능 제거).
