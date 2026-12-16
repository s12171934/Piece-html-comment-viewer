# 보드용 HTML 리뷰 실행 파일

이 크레이트는 HTML 리뷰 모듈과 AppKit 화면을 `peace piece` 보드의 [피스 실행 인터페이스](https://github.com/s12171934/mac-module-shell/blob/main/docs/module-contract.md#피스-실행-인터페이스)로 내보내는 `cdylib` 이다. 보드는 반환된 뷰를 장착하고, HTML 파일·폴더 선택과 댓글 저장은 이 실행 파일이 처리한다.

- 보드는 설치한 **커밋마다** `runtime/<commit>/piece-runtime.dylib` 을 찾는다.
- 저장소 루트의 `piece.json` 이 `runtimeBuild: { "manifestPath": "crates/peace-piece-runtime/Cargo.toml" }` 로 이 크레이트를 가리킨다.
- 보드는 먼저 `runtimeRelease.asset`(`piece-runtime.dylib`)을 `v<version>` 태그 GitHub 릴리스에서 받는다. 릴리스는
  `.github/workflows/piece-release.yml` 이 태그 push 때 아래와 같은 명령으로 빌드해 올린다(크기·SHA-256 확인, 로컬 서명, 심볼 검사).
- 릴리스를 받지 못하면 검증한 커밋의 소스를 임시 폴더에 풀고 아래 순서로 실행 파일을 만든다.
  1. `cargo metadata --locked` 로 이 `Cargo.toml` 이 `cdylib` 을 선언했는지 확인
  2. `cargo check` → `cargo build --locked --release --lib --target aarch64-apple-darwin`
  3. 나온 dylib 을 `piece-runtime.dylib` 로 복사해 임시 서명(`codesign -s -`)
  4. `codesign --verify --strict` 와 `peace_piece_runtime_{version,id,start,view,stop}` 심볼 검사
- 실행 파일은 커밋하지 않는다. `Cargo.lock` 은 반드시 커밋한다(`--locked`).

로컬에서 보드와 같은 빌드를 확인하려면:

```sh
cargo build --locked --release --lib --target aarch64-apple-darwin \
  --manifest-path crates/peace-piece-runtime/Cargo.toml
```

`piece-presentation` 바이너리는 모듈 선언의 사이드바 아이콘과 설정을 `target/presentation.json` 으로 내보낸다. `piece.json` 의 `presentation` 은 이 내용과 같아야 한다.
