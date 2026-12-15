# 제3자 고지

## SitePing 위젯 (`crates/html-review-webview/assets/siteping-widget.global.js`)

- 원본: https://github.com/siteping/siteping (MIT)
- 사용한 포크: https://github.com/s12171934/siteping
  - 기준 커밋: `c55dd264fc8391a84591f0d020d93ec1a9381e28` (main)
  - 빌드한 커밋: `1ed91b5a8c7601bc0c452497ffd0cb2a27fc0b83` (브랜치 `feat/marker-status`)
    추가한 것: 공개 이벤트 `markers:status`, 설정 `strictAnchorKey`.
- 빌드: 포크 루트에서 `bun install && bun run build` → `packages/widget/dist/index.global.js`
  (`@siteping/widget` 0.12.7, 전역 `SitePing`). 마지막 줄의 `//# sourceMappingURL=` 만 지우고 복사했다.
- 복사본 SHA-256: `279e8e3a44b4910d354a3991e647672df6192269362f62ad878c27c27ca46a1d`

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

- html2canvas-pro 2.5.2 — Copyright (c) 2024-present yorickshan and html2canvas-pro contributors, MIT License.
  번들 끝의 `Bundled license information` 주석에 원문 고지가 남아 있다.
