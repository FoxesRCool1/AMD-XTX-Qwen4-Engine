#!/usr/bin/env bash
# The distribution compiler lacks GL_EXT_integer_dot_product.
set -euo pipefail
dir="$RUNNER_TEMP/glslang"
mkdir -p "$dir"
cd "$dir"
curl --retry 3 -fsSL https://github.com/KhronosGroup/glslang/releases/download/16.6.0/glslang-16.6.0-linux-x86_64-release.tar.gz \
    -o glslang.tar.gz
echo "2c34071f56ecf39d16233294d3739cf43f981fd39080f2fd9dccb782101191ce  glslang.tar.gz" | sha256sum --check
tar -xzf glslang.tar.gz
bin=$(find "$dir" -name glslangValidator -path '*/bin/*' -print -quit)
test -x "$bin"
dirname "$bin" >> "$GITHUB_PATH"
