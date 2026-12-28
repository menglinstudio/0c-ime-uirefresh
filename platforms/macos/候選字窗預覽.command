#!/bin/zsh
set -eu
cd "${0:A:h}"

# 只編譯預覽視窗與候選字面板，沿用輸入法的 Swift 版本與部署目標。
mkdir -p build/preview
preview=build/preview/CandidatePreview
sources=(Sources/{Protocol,MarkedText,CandidateSize,CandidatePanel}.swift Preview/main.swift)
for source in "$0" "${sources[@]}"; do
    if [[ ! -x "$preview" || "$source" -nt "$preview" ]]; then
        print "正在準備候選字窗預覽…"
        xcrun swiftc -swift-version 5 -target "$(uname -m)-apple-macosx13.0" \
            -framework AppKit "${sources[@]}" -o "$preview"
        break
    fi
done
exec "$preview"
