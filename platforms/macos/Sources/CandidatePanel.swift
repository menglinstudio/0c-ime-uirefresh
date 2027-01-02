import AppKit

private enum CandidateGeometry {
    static let padding: CGFloat = 4
    static let cellPadding = NSEdgeInsets(top: 4, left: 8, bottom: 4, right: 8)
    static let cellHorizontalPadding = cellPadding.left + cellPadding.right
    static let cornerRadius: CGFloat = 12
    static let highlightRadius = cornerRadius - padding

    static func numberFont(for candidateFont: NSFont) -> NSFont {
        .systemFont(ofSize: candidateFont.pointSize * 2 / 3)
    }
}

final class CandidatePanel: NSPanel {
    var choose: ((Int) -> Void)?

    init() {
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                   backing: .buffered, defer: false)
        level = .popUpMenu
        isFloatingPanel = true
        hasShadow = true
        hidesOnDeactivate = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        isOpaque = false
        backgroundColor = .clear
        isReleasedWhenClosed = false
    }
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    /// App 是隱藏狀態時，面板排好版、orderFrontRegardless 也不會上螢幕：以 open -j（隱藏啟動）開起來的輸入法程式整個是隱藏的，
    /// 空白鍵、↓ 叫不出選字窗（#194，0.2.3 自動換版後以 open -g -j 啟動新版）。啟動時與每次顯示前解除隱藏，不搶前景。
    static func revealApp(_ app: NSApplication? = NSApp) {
        if let app, app.isHidden { app.unhideWithoutActivation() }
    }

    /// composition：浮動組字（#84），組字不在 App 裡，畫在面板最上面（提示之下）。
    func show(_ snapshot: Snapshot, at caret: NSRect, composition: Bool = false) {
        // #396：候選字大小。字級與留白一起照比例放大，排版靠 Auto Layout 撐開。
        // 放大後整個面板比螢幕的可用範圍還大（小螢幕、特大字級的直排加上提示、橫排的候選放不下一排）時
        // 一次縮小 2 點重排，最小到標準，不讓下面的候選或頁碼被截掉、候選不在格子裡折行。
        // 從上一次縮到的字級開始找（每個快照都從要求的字級一級一級縮，按一個鍵要重排好幾次面板）。
        let screen = NSScreen.screens.first { $0.frame.intersects(caret) } ?? NSScreen.main
        let bounds = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let requested = CandidateSize.fontSize
        let sizes = Self.ladder(requested)
        let start = fitMemo.flatMap { memo in
            memo.requested == requested && memo.bounds == bounds ? sizes.firstIndex(of: memo.points) : nil
        } ?? 0
        let stack: NSStackView
        if sizes.count == 1 {
            // 標準字級（或更小）沒有別的字級可選，不必量，跟 0.2.16 以前一樣排一次。
            stack = makeStack(snapshot, caret: caret, composition: composition, scale: requested / CandidateSize.standard).0
            measuredSizes = [requested]
            fitMemo = (requested, bounds, requested)
            guard !stack.arrangedSubviews.isEmpty else { orderOut(nil); return }
            contentView = CandidateSurface(stack)
        } else {
            var built: [Int: (NSStackView, CandidateSurface)] = [:]
            let at = Self.search(sizes, start: start, bounds: bounds.size) { index in
                let (stack, naturalWidth) = makeStack(snapshot, caret: caret, composition: composition,
                                                      scale: sizes[index] / CandidateSize.standard)
                let surface = CandidateSurface(stack)
                built[index] = (stack, surface)
                guard !stack.arrangedSubviews.isEmpty else { return .zero }
                // 放進面板才量：會折行的提示、標題、頁尾要在視窗裡才照面板的寬度折行，單獨量只算一行高，
                // 會把放不下的面板當成放得下（特大字級的直排加上提示，比螢幕高、下面被截掉）。
                contentView = surface
                let fitting = stack.fittingSize
                return NSSize(width: max(fitting.width, naturalWidth), height: fitting.height)
            }
            fitMemo = (requested, bounds, sizes[at])
            measuredSizes = built.keys.sorted().map { sizes[$0] }
            let surface: CandidateSurface
            (stack, surface) = built[at]!
            guard !stack.arrangedSubviews.isEmpty else { orderOut(nil); return }
            if contentView !== surface { contentView = surface }
        }
        let notices = snapshot.visibleNotices
        hideTimer?.invalidate()
        place(stack.fittingSize, below: caret)
        Self.revealApp()
        orderFrontRegardless()
        // 只有提示、沒有候選與補全時，幾秒後自己收起（沒有下一個按鍵時不一直擋在游標下方）；
        // 標示中的說明（引擎每個快照都送）留到標示結束。
        if !notices.isEmpty, stack.arrangedSubviews.count == notices.count, snapshot.markedText == nil {
            hideTimer = Timer.scheduledTimer(withTimeInterval: noticeSeconds, repeats: false) { [weak self] _ in self?.orderOut(nil) }
        }
    }

    /// 上一次縮到的字級（#396）：要求的字級與螢幕範圍都相同時，下一個快照從這一級開始找。
    private var fitMemo: (requested: CGFloat, bounds: NSRect, points: CGFloat)?
    /// 上一次 show 實際用的字級（測試用）。
    var fittedPoints: CGFloat? { fitMemo?.points }
    /// 上一次 show 排過哪些字級（測試用：從上次的字級開始時通常只排一次）。
    private(set) var measuredSizes: [CGFloat] = []

    /// 面板放不進螢幕的可用範圍（#396 縮小字級重排的條件）。
    static func overflows(_ size: NSSize, _ bounds: NSRect) -> Bool {
        size.height > bounds.height || size.width > bounds.width
    }

    /// 可以用的字級（#396）：從要求的字級每次小 2 點，最小到標準；要求的字級不大於標準時只有它自己。
    static func ladder(_ requested: CGFloat) -> [CGFloat] {
        var sizes = [requested]
        while let last = sizes.last, last > CandidateSize.standard {
            sizes.append(max(CandidateSize.standard, last - 2))
        }
        return sizes
    }

    /// 照比例估面板大小時多給的餘裕：文字排版逐行取整數，實際大小跟等比估計會差一點；寧可多排一次，
    /// 不要漏掉放得下的字級。
    static let estimateSlack: CGFloat = 1.03

    /// 在字級表（由大到小）裡找放得進 bounds 的最大字級，回傳它的位置；最小的一級放不下也用它。
    /// measure 排出某一級的面板、回傳它的大小（多排是候選不折行時的寬度）。從 start（上一次縮到的那一級）開始：
    /// 字級、留白都照比例放大，面板大小也大約照比例變，所以照排出來的大小估其他字級，放得下就往大的估、
    /// 放不下就往小的估，直接排估出來放得下的最大一級；估不下的字級不排。排過放得下與放不下的字級夾出範圍，
    /// 結果跟從最大一級一級一級往下排相同，通常排一兩次就好。
    static func search(_ sizes: [CGFloat], start: Int, bounds: NSSize, measure: (Int) -> NSSize) -> Int {
        let box = NSRect(origin: .zero, size: bounds)
        func roughlyFits(_ size: NSSize, from: CGFloat, to: CGFloat) -> Bool {
            size.width * to / from <= bounds.width * estimateSlack && size.height * to / from <= bounds.height * estimateSlack
        }
        let last = sizes.count - 1
        var good: Int? // 排過放得下的最大字級
        var bad: Int? // 排過放不下的最小字級
        var i = min(max(0, start), last)
        while true {
            let size = measure(i)
            if !overflows(size, box) {
                good = i
                guard let j = ((bad.map { $0 + 1 } ?? 0)..<i).first(where: { roughlyFits(size, from: sizes[i], to: sizes[$0]) }) else { return i }
                i = j
            } else {
                bad = i
                let upper = good.map { $0 - 1 } ?? last
                if i >= upper { return good ?? i }
                i = ((i + 1)...upper).first { roughlyFits(size, from: sizes[i], to: sizes[$0]) } ?? upper
            }
        }
    }

    /// 照快照排好面板內容；scale 是候選字大小對標準 16 點的比例（#396）。
    /// 回傳排好的面板與多排時候選不折行所需的寬度（直排是 0，面板自己的寬度就是）。
    private func makeStack(_ snapshot: Snapshot, caret: NSRect, composition: Bool, scale: CGFloat) -> (NSStackView, CGFloat) {
        let stack = NSStackView()
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 2 * scale
        let padding = CandidateGeometry.padding
        let inset = NSEdgeInsets(top: padding, left: padding, bottom: padding, right: padding)
        stack.edgeInsets = inset
        var naturalWidth: CGFloat = 0
        if let candidates = snapshot.candidates {
            let columns = max(1, min(candidates.columns ?? 1, 10))
            let screen = NSScreen.screens.first { $0.frame.intersects(caret) } ?? NSScreen.main
            let gap: CGFloat = 4
            let multipleRows = columns > 1 && candidates.items.count > columns
            let available = max(100, (screen?.visibleFrame.width ?? 1440) - inset.left - inset.right)
            let widthCap = (candidates.kind == "kaomoji" ? 240 : 160) * scale
            // 頁碼和候選列的選字鍵靠左對齊，量寬時也要算入相同的左右內距。
            var hints = ["\(candidates.page + 1)/\(candidates.pages) 頁"]
            if candidates.preview == true {
                if candidates.pages > 1 { hints.append("PgUp/PgDn 翻頁") }
            } else if candidates.autoListed == true {
                if candidates.pages > 1 { hints.append("空白鍵翻頁") }
            } else if columns > 1 {
                hints.append("↑ ↓ 翻頁")
            } else {
                hints.append("← → 翻頁")
            }
            let title = candidates.title ?? ""
            let heading: String
            if title.hasPrefix("Tab → ") {
                heading = ""
                hints.append("Tab 切換" + String(title.dropFirst("Tab → ".count)))
            } else if let tab = title.range(of: " · Tab → ") {
                let category = title[..<tab.lowerBound]
                heading = category == "最近" ? "" : String(category)
                hints.append("Tab 切換" + String(title[tab.upperBound...]))
            } else {
                heading = title
            }
            let footer = NSTextField(labelWithString: hints.joined(separator: "　　"))
            footer.font = CandidateGeometry.numberFont(for: .systemFont(ofSize: CandidateSize.standard * scale))
            footer.alignment = .left
            footer.textColor = NSColor.labelColor.withAlphaComponent(0.48)
            footer.maximumNumberOfLines = 1
            footer.lineBreakMode = .byTruncatingTail
            let footerWidth = ceil(footer.intrinsicContentSize.width) + CandidateGeometry.cellHorizontalPadding
            let minimumWidth = min(footerWidth, available)
            // 改字時省略「修改『…』」這一列，符號與其他選單仍保留標題。
            if !heading.isEmpty, !heading.hasPrefix("修改「") {
                let label = NSTextField(wrappingLabelWithString: heading)
                label.textColor = .secondaryLabelColor
                label.font = .systemFont(ofSize: 12 * scale)
                label.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
                stack.addArrangedSubview(label)
                // NSStackView 不替撐開面板的標籤留右邊的空白，要自己限制。
                label.widthAnchor.constraint(lessThanOrEqualTo: stack.widthAnchor, constant: -(inset.left + inset.right)).isActive = true
                label.widthAnchor.constraint(lessThanOrEqualToConstant: available).isActive = true
            }
            // 字母鍵標的寬度不同（w 寬、f 窄），候選從這一頁最寬的鍵標之後開始，上下列才對齊（#458）。
            let keys = candidates.items.indices.map { snapshot.candidateKey($0) }
            let keyWidth = keys.map { CandidateRow.prefixWidth($0, scale: scale) }.max() ?? 0
            let buttons = candidates.items.enumerated().map { index, candidate in
                let button = CandidateRow(candidate, key: keys[index], keyWidth: keyWidth,
                                          highlighted: index == candidates.highlight, scale: scale)
                button.target = self
                button.action = #selector(selectCandidate(_:))
                return button
            }
            if columns == 1 {
                for button in buttons {
                    stack.addArrangedSubview(button)
                    button.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -(inset.left + inset.right)).isActive = true
                }
            } else {
                var widths = buttons.map { $0.singleLineWidth }
                let count = max(1, min(columns, widths.count))
                let gaps = CGFloat(count - 1) * gap
                let budget = available - gaps
                let minimum = minimumWidth - gaps
                if multipleRows {
                    // 多排依整頁最寬的項目對齊，頁尾較寬時由所有欄位均分。
                    let widest = min(widthCap, widths.max() ?? 0)
                    let content = max(widest * CGFloat(count), minimum)
                    let cellWidth = min(content, budget) / CGFloat(count)
                    widths = Array(repeating: cellWidth, count: widths.count)
                    let width = min(content, budget) + gaps + inset.left + inset.right
                    stack.widthAnchor.constraint(equalToConstant: width).isActive = true
                    naturalWidth = max(widest * CGFloat(count) + gaps, footerWidth) + inset.left + inset.right
                } else {
                    let total = widths.reduce(0, +)
                    naturalWidth = max(total + gaps, footerWidth) + inset.left + inset.right
                    if total < minimum {
                        // 先保留超過平均寬度的長詞，其餘候選等寬填滿頁尾。
                        var remaining = minimum
                        for (rank, index) in widths.indices.sorted(by: { widths[$0] > widths[$1] }).enumerated() {
                            let share = remaining / CGFloat(widths.count - rank)
                            widths[index] = max(widths[index], share)
                            remaining -= widths[index]
                        }
                    } else if total > budget {
                        // 空間不足時，短詞保留原寬，較長的詞分配剩餘空間。
                        var remaining = budget
                        for (rank, index) in widths.indices.sorted(by: { widths[$0] < widths[$1] }).enumerated() {
                            let share = floor(remaining / CGFloat(widths.count - rank))
                            widths[index] = min(widths[index], share)
                            remaining -= widths[index]
                        }
                    }
                }
                for start in stride(from: 0, to: buttons.count, by: columns) {
                    let row = NSStackView()
                    row.orientation = .horizontal
                    row.alignment = .top
                    row.spacing = gap
                    let cells = buttons[start..<min(start + columns, buttons.count)]
                    for index in cells.indices {
                        let button = buttons[index]
                        button.fitCell(width: widths[index])
                        row.addArrangedSubview(button)
                    }
                    let height = cells.map { $0.intrinsicContentSize.height }.max() ?? 0
                    for button in cells { button.heightAnchor.constraint(equalToConstant: height).isActive = true }
                    if start > 0, let previous = stack.arrangedSubviews.last {
                        stack.setCustomSpacing(gap, after: previous)
                    }
                    stack.addArrangedSubview(row)
                    // 單排由內容撐開視窗，最後一格的反白也要留出右側內距。
                    cells.last?.trailingAnchor.constraint(lessThanOrEqualTo: stack.trailingAnchor,
                                                          constant: -inset.right).isActive = true
                }
            }
            // 頁尾與最後一列候選保持固定間距。
            if let lastRow = stack.arrangedSubviews.last {
                stack.setCustomSpacing(gap, after: lastRow)
            }
            let footerRow = NSStackView(views: [footer])
            footerRow.edgeInsets = CandidateGeometry.cellPadding
            stack.addArrangedSubview(footerRow)
            NSLayoutConstraint.activate([
                footerRow.trailingAnchor.constraint(equalTo: stack.trailingAnchor, constant: -inset.right),
                footerRow.widthAnchor.constraint(greaterThanOrEqualToConstant: minimumWidth),
                footer.widthAnchor.constraint(equalTo: footerRow.widthAnchor, constant: -CandidateGeometry.cellHorizontalPadding)
            ])
        }
        if let suggestion = snapshot.suggestion, !suggestion.isEmpty {
            // Tab 補全提示（長詞補全、近音修正、神經次佳、英文補全共用）跟候選同字級（#118）。
            // 前面畫成鍵帽的 Tab；以前用 ⇥，看不出是哪個鍵。
            let label = NSTextField(labelWithString: suggestion)
            label.font = .systemFont(ofSize: CandidateSize.standard * scale)
            label.textColor = .labelColor
            label.setAccessibilityIdentifier("suggestion")
            let row = NSStackView(views: [Self.keycap(snapshot.suggestionKey == "Right" ? "→" : "Tab", scale: scale), label])
            row.alignment = .centerY
            row.spacing = 8
            row.edgeInsets = CandidateGeometry.cellPadding
            stack.addArrangedSubview(row)
            row.trailingAnchor.constraint(lessThanOrEqualTo: stack.trailingAnchor, constant: -inset.right).isActive = true
        }
        // 讀音提示（#162）：中英混打打 20 時在游標下方顯示 ㄉㄢ，比照常見注音輸入法在數字下方附注音，事先看得出按空白會出中文
        // （Enter 留數字）。只有讀音本身，面板很小、不擋字；開候選時引擎不送。
        if let reading = snapshot.visibleReading {
            let label = NSTextField(labelWithString: reading)
            label.font = .systemFont(ofSize: 15 * scale)
            label.textColor = .labelColor
            label.setAccessibilityIdentifier("reading")
            stack.addArrangedSubview(label)
        }
        if composition, let preedit = snapshot.preedit, !snapshot.text.isEmpty {
            stack.insertArrangedSubview(CompositionLine(preedit, cursor: snapshot.cursor.utf16, scale: scale), at: 0)
        }
        // 標示中（Shift＋←／→，#123）說明 Enter 會加入哪幾個字：VS Code 等自己畫組字的 App 看不出底線樣式，
        // 這行在每個 App 都看得到。新引擎會以提示送出說明（含讀音與不能加入的原因），這時不重複顯示。
        if let marked = snapshot.markedText, snapshot.visibleNotices.isEmpty {
            let label = NSTextField(wrappingLabelWithString: "Enter 加入詞庫：\(marked)　Esc 取消")
            label.font = .systemFont(ofSize: 14 * scale)
            label.textColor = .secondaryLabelColor
            label.setAccessibilityIdentifier("mark")
            stack.insertArrangedSubview(label, at: 0)
        }
        // 提示（例如「已加入詞庫：世傑」、反悔鍵的結果，#123）放在最上面，候選窗開著時也看得到；
        // 下一個按鍵的快照沒有提示就消失。
        let notices = snapshot.visibleNotices
        for (offset, notice) in notices.enumerated() {
            let label = NSTextField(wrappingLabelWithString: notice)
            label.font = .systemFont(ofSize: 14 * scale, weight: .medium)
            label.textColor = .labelColor
            label.setAccessibilityIdentifier("notice")
            stack.insertArrangedSubview(label, at: offset)
        }
        return (stack, naturalWidth)
    }

    /// 畫成鍵帽的按鍵名稱：圓角外框加小字。NSBox 的外框顏色會跟著深淺色外觀換。
    private static func keycap(_ name: String, scale: CGFloat) -> NSView {
        let label = NSTextField(labelWithString: name)
        label.font = .systemFont(ofSize: 12 * scale, weight: .medium)
        let keyColor = NSColor.labelColor.withAlphaComponent(0.48)
        label.textColor = keyColor
        label.translatesAutoresizingMaskIntoConstraints = false
        let box = NSBox()
        box.boxType = .custom
        box.titlePosition = .noTitle
        box.cornerRadius = 4 * scale
        box.borderWidth = 1
        box.borderColor = keyColor
        box.fillColor = .clear
        box.setAccessibilityIdentifier("suggestion-key")
        box.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: 5 * scale),
            label.trailingAnchor.constraint(equalTo: box.trailingAnchor, constant: -5 * scale),
            label.topAnchor.constraint(equalTo: box.topAnchor, constant: 2 * scale),
            label.bottomAnchor.constraint(equalTo: box.bottomAnchor, constant: -2 * scale)
        ])
        return box
    }

    /// 只有提示時面板停留的秒數。
    var noticeSeconds: TimeInterval = 3
    /// 只有提示的面板是否排定自動收起（測試用）。
    var hidesAutomatically: Bool { hideTimer?.isValid == true }

    private var hideTimer: Timer?

    /// 在游標下方短暫顯示一段提示（例如切換中英時的「中」「英」），一段時間後自動隱藏。
    func showHint(_ text: String, at caret: NSRect, for seconds: TimeInterval = 0.8) {
        let scale = CandidateSize.scale // #396：跟候選字一起放大
        let label = NSTextField(labelWithString: text)
        label.font = .systemFont(ofSize: CandidateSize.standard * scale, weight: .medium)
        let stack = NSStackView(views: [label])
        stack.edgeInsets = NSEdgeInsets(top: 4 * scale, left: 10 * scale, bottom: 4 * scale, right: 10 * scale)
        contentView = CandidateSurface(stack)
        place(stack.fittingSize, below: caret)
        Self.revealApp()
        orderFrontRegardless()
        hideTimer?.invalidate()
        hideTimer = Timer.scheduledTimer(withTimeInterval: seconds, repeats: false) { [weak self] _ in self?.orderOut(nil) }
    }

    private func place(_ size: NSSize, below caret: NSRect) {
        let screen = NSScreen.screens.first { $0.frame.intersects(caret) } ?? NSScreen.main
        let bounds = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        setFrame(NSRect(origin: Self.origin(for: size, below: caret, in: bounds), size: size), display: true)
    }

    /// 面板左下角的位置：游標下方，放不下就放上方，不超出螢幕的可用範圍。上下都放不下時（特大字級的直排候選、
    /// 游標在螢幕中間附近，#396）放在空間較大的一邊再推回螢幕內，蓋住游標那一行的機會最小；以前一律翻到上方，
    /// 游標在下半部時面板被推回來蓋住游標。
    static func origin(for size: NSSize, below caret: NSRect, in bounds: NSRect) -> NSPoint {
        let x = min(max(caret.minX, bounds.minX), max(bounds.minX, bounds.maxX - size.width))
        let roomBelow = caret.minY - 4 - bounds.minY
        let roomAbove = bounds.maxY - caret.maxY - 4
        var y = caret.minY - size.height - 4
        if size.height > roomBelow && (size.height <= roomAbove || roomAbove > roomBelow) { y = caret.maxY + 4 }
        y = min(max(y, bounds.minY), max(bounds.minY, bounds.maxY - size.height))
        return NSPoint(x: x, y: y)
    }

    @objc private func selectCandidate(_ sender: NSButton) { choose?(sender.tag) }
}

/// 玻璃只畫在底層，文字與按鈕獨立疊在上方，切換透明度時仍可選字。
/// 降低透明度時隱藏效果，改用系統實色；外觀與輔助使用設定可在面板開啟時變更。
final class CandidateSurface: NSView {
    private let effect: NSView
    private var accessibilityObserver: NSObjectProtocol?
    private let reduceTransparency: () -> Bool

    private static func makeBackdrop() -> NSView {
        #if compiler(>=6.2)
        if #available(macOS 26.0, *) {
            let glass = NSGlassEffectView()
            glass.style = .regular
            glass.cornerRadius = CandidateGeometry.cornerRadius
            return glass
        }
        #endif
        // 輸入法面板不取得鍵盤焦點，舊系統須明確啟用毛玻璃。
        let effect = NSVisualEffectView()
        effect.material = .popover
        effect.blendingMode = .behindWindow
        effect.state = .active
        return effect
    }

    init(_ stack: NSStackView, reduceTransparency: @escaping () -> Bool = {
        NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
    }) {
        self.reduceTransparency = reduceTransparency
        self.effect = Self.makeBackdrop()
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = CandidateGeometry.cornerRadius
        layer?.masksToBounds = true
        for view in [effect, stack] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
            NSLayoutConstraint.activate([
                view.leadingAnchor.constraint(equalTo: leadingAnchor),
                view.trailingAnchor.constraint(equalTo: trailingAnchor),
                view.topAnchor.constraint(equalTo: topAnchor),
                view.bottomAnchor.constraint(equalTo: bottomAnchor)
            ])
        }
        accessibilityObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in self?.updateSurface() }
        updateSurface()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit {
        if let observer = accessibilityObserver { NSWorkspace.shared.notificationCenter.removeObserver(observer) }
    }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateSurface()
    }
    private func updateSurface() {
        let reduceTransparency = reduceTransparency()
        effect.isHidden = reduceTransparency
        // Liquid Glass 自帶邊緣亮光，避免另外疊一圈描邊。
        layer?.borderWidth = (reduceTransparency || effect is NSVisualEffectView) ? 0.5 : 0
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = reduceTransparency ? NSColor.windowBackgroundColor.cgColor : nil
            layer?.borderColor = NSColor.separatorColor.cgColor
        }
    }
}

/// 浮動組字（#84）的組字列：跟 App 裡的組字一樣的底線樣式（MarkedText），加上游標。
final class CompositionLine: NSView {
    let text: NSAttributedString
    let cursor: Int
    private let scale: CGFloat

    /// scale 是候選字大小（#396）對標準 16 點的比例。
    init(_ segments: [Snapshot.Segment], cursor: Int, scale: CGFloat = 1) {
        self.scale = scale
        let styled = NSMutableAttributedString(attributedString: MarkedText.attributed(segments))
        let whole = NSRange(location: 0, length: styled.length)
        styled.addAttribute(.font, value: NSFont.systemFont(ofSize: CandidateSize.standard * scale), range: whole)
        styled.enumerateAttribute(.foregroundColor, in: whole) { value, range, _ in
            if value == nil { styled.addAttribute(.foregroundColor, value: NSColor.labelColor, range: range) }
        }
        text = styled
        self.cursor = min(max(0, cursor), styled.length)
        super.init(frame: .zero)
        setAccessibilityIdentifier("composition")
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityValue(styled.string)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var intrinsicContentSize: NSSize {
        let size = text.size()
        return NSSize(width: ceil(size.width) + 4, height: max(ceil(size.height), 22 * scale) + 4)
    }

    override func draw(_ dirtyRect: NSRect) {
        let size = text.size()
        let y = (bounds.height - size.height) / 2
        text.draw(at: NSPoint(x: 1, y: y))
        let x = 1 + text.attributedSubstring(from: NSRange(location: 0, length: cursor)).size().width
        NSColor.controlAccentColor.setFill()
        NSRect(x: floor(x), y: y + 1, width: max(2, floor(2 * scale)), height: size.height - 2).fill()
    }
}

/// 文字不攔截滑鼠，整列（包含右側標籤）都送同一個候選 ID。
private final class CandidateText: NSTextField {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

private final class CandidateRow: NSButton {
    private let textField = CandidateText(labelWithString: "")
    private let labelField = CandidateText(labelWithString: "")
    private let candidateHighlighted: Bool
    private var gridWidth: CGFloat?
    private let scale: CGFloat
    /// 這一頁有鍵標、這一項沒有（自訂碼表的選字鍵同時是字根的那一格）時，候選往右讓出鍵標的寬度，上下列才對齊。
    private let indent: CGFloat
    private var labelGap: CGFloat { labelField.stringValue.isEmpty ? 0 : 8 * scale }
    /// 單排依每一項的文字、標籤與左右留白決定寬度。
    var singleLineWidth: CGFloat {
        ceil(indent + textField.intrinsicContentSize.width + labelGap + labelField.intrinsicContentSize.width + CandidateGeometry.cellHorizontalPadding)
    }

    // 測量與顯示共用同一段鍵標。只縮小數字，保留原本兩個空白的寬度。
    private static func prefix(_ key: String, scale: CGFloat, color: NSColor = .labelColor) -> NSMutableAttributedString {
        let text = NSMutableAttributedString(string: key.isEmpty ? "" : "\(key)  ",
                                            attributes: [.font: NSFont.systemFont(ofSize: CandidateSize.standard * scale), .foregroundColor: color])
        if !key.isEmpty && key.allSatisfy(\.isNumber) {
            let range = NSRange(location: 0, length: key.utf16.count)
            let candidateFont = NSFont.systemFont(ofSize: CandidateSize.standard * scale)
            let numberFont = CandidateGeometry.numberFont(for: candidateFont)
            // 數字與候選共用文字框，用大寫字高差的一半讓兩者的視覺中心對齊。
            text.addAttribute(.font, value: numberFont, range: range)
            text.addAttribute(.baselineOffset, value: (candidateFont.capHeight - numberFont.capHeight) / 2, range: range)
            text.addAttribute(.foregroundColor, value: color.withAlphaComponent(0.48), range: range)
        }
        return text
    }
    /// 鍵標連同後面的空白有多寬；沒有鍵標時是 0。
    static func prefixWidth(_ key: String, scale: CGFloat) -> CGFloat {
        prefix(key, scale: scale).size().width
    }

    /// key 是鍵標（#112，1、q、;）；空字串時不畫（英文模式的補字候選、現在按不到選字鍵的字）。keyWidth 是這一頁最寬的鍵標（prefixWidth）。
    /// scale 是候選字大小（#396）對標準 16 點的比例。
    init(_ candidate: Snapshot.Candidate, key: String, keyWidth: CGFloat, highlighted: Bool, scale: CGFloat) {
        self.candidateHighlighted = highlighted
        self.scale = scale
        let color: NSColor = highlighted ? .selectedMenuItemTextColor : .labelColor
        let line = Self.prefix(key, scale: scale, color: color)
        let prefixLength = line.length
        indent = prefixLength == 0 ? keyWidth : 0
        // 較窄的鍵標把差距補在最後一個空白的字距上，文字內容不變。
        let keyPadding = keyWidth - line.size().width
        if prefixLength > 0, keyPadding > 0 {
            line.addAttribute(.kern, value: keyPadding, range: NSRange(location: prefixLength - 1, length: 1))
        }
        let candidateFont = NSFont.systemFont(ofSize: CandidateSize.standard * scale)
        line.append(NSAttributedString(string: candidate.text, attributes: [.font: candidateFont, .foregroundColor: color]))
        super.init(frame: .zero)
        tag = candidate.id
        isBordered = false
        alignment = .left
        font = .systemFont(ofSize: CandidateSize.standard * scale)
        title = line.string
        contentTintColor = color
        attributedTitle = line
        textField.attributedStringValue = line
        // 暫時只顯示附註，略過常用、個人常用與關聯分類。
        let detail = candidate.note ?? ""
        if detail == "近音" || detail.hasPrefix("近音 ") {
            labelField.stringValue = "相近音"
        } else if detail != "原始按鍵" {
            labelField.stringValue = detail
        }
        labelField.font = .systemFont(ofSize: 12 * scale)
        labelField.textColor = highlighted ? .selectedMenuItemTextColor : .secondaryLabelColor
        labelField.alignment = .right
        labelField.maximumNumberOfLines = 1
        labelField.lineBreakMode = .byTruncatingTail
        for field in [textField, labelField] {
            field.translatesAutoresizingMaskIntoConstraints = false
            addSubview(field)
            field.centerYAnchor.constraint(equalTo: centerYAnchor).isActive = true
        }
        let padding = CandidateGeometry.cellPadding
        NSLayoutConstraint.activate([
            textField.leadingAnchor.constraint(equalTo: leadingAnchor, constant: padding.left + indent),
            labelField.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -padding.right),
            labelField.leadingAnchor.constraint(greaterThanOrEqualTo: textField.trailingAnchor, constant: labelGap)
        ])
        wantsLayer = true
        layer?.cornerRadius = CandidateGeometry.highlightRadius
        let spoken = key == "␣" ? "空白鍵  " + candidate.text : title // 旁白要唸得出是哪個鍵
        setAccessibilityLabel([spoken, detail].filter { !$0.isEmpty }.joined(separator: " "))
        updateHighlight()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    /// 橫向空間不足時先讓候選文字折行，附註留在右側同一列。
    func fitCell(width: CGFloat) {
        gridWidth = width
        widthAnchor.constraint(equalToConstant: width).isActive = true
        let available = width - CandidateGeometry.cellHorizontalPadding - indent - labelGap
        let badgeWidth = min(labelField.intrinsicContentSize.width, max(0, available - 20 * scale))
        labelField.widthAnchor.constraint(equalToConstant: badgeWidth).isActive = true
        textField.maximumNumberOfLines = 0
        textField.lineBreakMode = .byWordWrapping
        textField.preferredMaxLayoutWidth = max(1, available - badgeWidth)
        textField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        invalidateIntrinsicContentSize()
    }

    override var intrinsicContentSize: NSSize {
        let padding = CandidateGeometry.cellPadding
        let height = ceil(max(20 * scale, textField.intrinsicContentSize.height, labelField.intrinsicContentSize.height))
        return NSSize(width: gridWidth ?? singleLineWidth, height: height + padding.top + padding.bottom)
    }
    override func draw(_ dirtyRect: NSRect) {} // 文字由子視圖繪製，整列仍是可點擊的 NSButton
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateHighlight()
    }
    private func updateHighlight() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = candidateHighlighted ? NSColor.selectedContentBackgroundColor.cgColor : nil
        }
    }
}
