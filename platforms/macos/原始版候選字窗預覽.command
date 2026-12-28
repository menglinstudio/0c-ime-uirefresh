#!/bin/zsh
set -eu
cd "${0:A:h}"

# 固定使用改版前的 0.9.10，讓兩個預覽能同時開啟。
revision=dd9b0c4335c6293bb8f70d4fbdca853cfbf2402a
dir="build/preview/$revision"
mkdir -p "$dir"
sources=()
for file in Protocol MarkedText CandidateSize CandidatePanel; do
    sourceFile="$dir/$file.swift"
    if [[ ! -f "$sourceFile" ]]; then
        git show "$revision:platforms/macos/Sources/$file.swift" > "$sourceFile.tmp"
        mv "$sourceFile.tmp" "$sourceFile"
    fi
    sources+=("$sourceFile")
done
sources+=(Preview/main.swift)
preview="$dir/OriginalCandidatePreview"
for sourceFile in "$0" "${sources[@]}"; do
    if [[ ! -x "$preview" || "$sourceFile" -nt "$preview" ]]; then
        print "正在準備原始版候選字窗預覽…"
        xcrun swiftc -swift-version 5 -target "$(uname -m)-apple-macosx13.0" \
            -module-cache-path "$PWD/build/ModuleCache" \
            -framework AppKit "${sources[@]}" -o "$preview"
        break
    fi
done
exec "$preview" --original
