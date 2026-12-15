# 보드용 HTML 리뷰 실행 파일

이 크레이트는 HTML 리뷰 모듈과 AppKit 화면을 `peace piece` 보드의 [피스 실행 인터페이스](https://github.com/s12171934/mac-module-shell/blob/main/docs/module-contract.md#피스-실행-인터페이스)로 내보내는 `cdylib` 이다. 보드는 반환된 뷰를 장착하고, HTML 파일·폴더 선택과 댓글 저장은 이 실행 파일이 처리한다.

- 보드는 설치한 **커밋마다** `runtime/<commit>/piece-runtime.dylib` 을 찾는다. 실행 파일이 없는 커밋은 열 수 없다.
- 그래서 저장소 루트의 `piece.json` 이 `runtimeArtifact: "dist/piece-runtime.dylib"` 로 같은 커밋에 든 실행 파일을 가리킨다.
- 모듈 소스(`crates/*`)를 바꾸는 커밋은 실행 파일도 다시 빌드해 함께 커밋한다.

```sh
scripts/build-piece-runtime.sh
```

스크립트는 릴리스 빌드 → `dist/piece-runtime.dylib` 복사 → 설치 이름을 `@rpath/piece-runtime.dylib` 로 바꿈 → 임시 서명(`codesign -s -`) → `codesign --verify --strict` 순서로 돈다. 보드는 업데이트 때 같은 서명 검사와 `peace_piece_runtime_{version,id,start,view,stop}` 심볼 검사를 한다.

`piece-presentation` 바이너리는 모듈 선언의 사이드바 아이콘과 설정을 `target/presentation.json` 으로 내보낸다. `piece.json` 의 `presentation` 은 이 내용과 같아야 한다.
