#!/bin/sh
# 보드(peace piece)가 실행할 피스 실행 파일을 빌드해 dist/piece-runtime.dylib 로 둔다.
# 소스를 바꿨으면 이 스크립트를 다시 돌려 같은 커밋에 dylib 을 함께 커밋한다.
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked -p html-review-piece-runtime
mkdir -p dist
cp target/release/libhtml_review_piece_runtime.dylib dist/piece-runtime.dylib
install_name_tool -id @rpath/piece-runtime.dylib dist/piece-runtime.dylib
codesign --force --sign - dist/piece-runtime.dylib
codesign --verify --strict dist/piece-runtime.dylib
target/release/piece-presentation > target/presentation.json
echo "dist/piece-runtime.dylib 갱신. piece.json 의 presentation 은 target/presentation.json 과 같아야 한다."
