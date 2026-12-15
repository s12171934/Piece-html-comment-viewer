# 제3자 고지

## SitePing 위젯 (`crates/html-review-webview/assets/siteping-widget.global.js`)

- 원본: https://github.com/siteping/siteping (MIT)
- 사용한 포크: https://github.com/s12171934/siteping
  - 기준 커밋: `c55dd264fc8391a84591f0d020d93ec1a9381e28` (main)
  - 빌드한 커밋: `0f31d6eb90ee7c52f0ab6b36868ddba925a4d52a` (브랜치 `feat/sidebar-controls-trim`,
    `feat/marker-status` 위)
    추가한 것: 공개 이벤트 `markers:status`, 설정 `strictAnchorKey`, `showFab`, `showPanel`, `commentOnly`,
    `pinLabel`, `elementInspector`(개발자도구식 요소 강조), 인스턴스 메서드 `startAnnotation`·`cancelAnnotation`·
    `setMarkersVisible`·`anchorElement`·`inspect`·`commentOn`.
    걷어낸 것: 화면 캡처(`screenshot.ts`)와 그 의존성 html2canvas-pro. `enableScreenshot` 은 경고만 남기고 무시한다.
- 빌드: 포크 루트에서 `bun install && bun run build` → `packages/widget/dist/index.global.js`
  (`@siteping/widget` 0.12.7, 전역 `SitePing`). 마지막 줄의 `//# sourceMappingURL=` 만 지우고 복사했다.
- 복사본 SHA-256: `a6811da9103441385b32c282b036b597ea38c318629e37b3f3b0010cc993038b`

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
