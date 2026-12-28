import AppKit

// 只提供畫面資料。視窗、選取效果、字級與排版一律由正式的 CandidatePanel 處理。
final class Preview: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 880, height: 610),
                                  styleMask: [.titled, .closable, .miniaturizable, .resizable],
                                  backing: .buffered, defer: false)
    private let panel = CandidatePanel()
    private let stage = NSView()
    private let sample = NSPopUpButton(frame: .zero, pullsDown: false)
    private let layout = NSSegmentedControl(labels: ["直排", "橫排", "多排"], trackingMode: .selectOne, target: nil, action: nil)
    private let sizes: [CGFloat] = [CandidateSize.standard, 24, 32]
    private lazy var size = NSSegmentedControl(labels: sizes.map { String(Int($0)) }, trackingMode: .selectOne, target: nil, action: nil)
    private let theme = NSSegmentedControl(labels: ["系統", "淺色", "深色"], trackingMode: .selectOne, target: nil, action: nil)
    private var selected = 1

    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = CommandLine.arguments.contains("--original") ? "原始版候選字窗預覽（0.9.10）" : "候選字窗預覽"
        window.isReleasedWhenClosed = false
        window.contentMinSize = NSSize(width: 700, height: 360)
        sample.addItems(withTitles: ["單字", "詞組", "附註與標籤", "浮動組字", "表情符號", "Tab 補全", "逗號選項", "句號選項"])
        for (control, label) in [(sample as NSControl, "範例"), (layout, "排列"), (size, "字級"), (theme, "外觀")] {
            control.target = self
            control.action = #selector(refresh(_:))
            control.setAccessibilityLabel(label)
        }
        layout.selectedSegment = 0
        size.selectedSegment = 0
        theme.selectedSegment = 0

        let controls = NSStackView(views: [sample, layout, NSTextField(labelWithString: "字級"), size, theme])
        controls.spacing = 16
        let hint = NSTextField(labelWithString: "點選候選字或按方向鍵切換反白")
        hint.textColor = .secondaryLabelColor
        hint.font = .systemFont(ofSize: 12)
        let root = window.contentView!
        for view in [controls, stage, hint] {
            view.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(view)
        }
        NSLayoutConstraint.activate([
            controls.topAnchor.constraint(equalTo: root.topAnchor, constant: 18),
            controls.centerXAnchor.constraint(equalTo: root.centerXAnchor),
            stage.topAnchor.constraint(equalTo: controls.bottomAnchor, constant: 16),
            stage.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            stage.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            stage.bottomAnchor.constraint(equalTo: hint.topAnchor, constant: -12),
            hint.centerXAnchor.constraint(equalTo: root.centerXAnchor),
            hint.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -12)
        ])
        panel.choose = { [weak self] id in
            self?.selected = id
            self?.refresh()
        }
        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, event.window === self.window,
                  event.modifierFlags.intersection([.command, .option, .control]).isEmpty else { return event }
            let count = self.samples[self.sample.indexOfSelectedItem].count
            guard count > 0 else { return event }
            let stride = self.layout.selectedSegment == 2 ? 3 : 1
            let delta: Int
            switch event.keyCode {
            case 123: delta = -1
            case 124: delta = 1
            case 125: delta = stride
            case 126: delta = -stride
            default: return event
            }
            self.selected = (self.selected + delta + count) % count
            self.refresh()
            return nil
        }
        // 真實候選窗不搶焦點。預覽時讓它跟隨主視窗移動、最小化與隱藏。
        panel.collectionBehavior = [.fullScreenAuxiliary]
        panel.hidesOnDeactivate = true
        window.addChildWindow(panel, ordered: .above)
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        window.delegate = self
        refresh()
    }

    private let samples = [
        ["是", "事", "市", "式", "試", "視"],
        ["世界", "世界觀", "世界各地", "世界盃", "世界地圖", "世界衛生組織"],
        ["臺灣", "台灣", "臺灣人", "台灣人", "臺北", "台北"],
        ["天氣", "天晴", "天青", "天際", "天氣預報", "天氣很好"],
        ["🌤️", "🌧️", "☀️", "🌈", "⛅️", "🌙"],
        [], // Tab 補全只顯示提示窗。
        ["，", "、", "﹐", "､", "　", "《", "〈", "＜"],
        ["。", "．", "｡", "⋯", "…", "……", "　", "‧", "·", "》", "〉", "＞"]
    ]

    @objc private func refresh(_ sender: Any? = nil) {
        let index = sample.indexOfSelectedItem
        let words = samples[index]
        let tabOnly = words.isEmpty
        layout.isEnabled = !tabOnly
        if (sender as? NSPopUpButton) === sample || selected >= words.count { selected = 0 }
        let notes: [String?] = [nil, nil, nil, "我的詞彙", "近音 ㄊㄞˊ", nil]
        let pageSize = 10
        let page = selected / pageSize
        let visible = words.dropFirst(page * pageSize).prefix(pageSize)
        let items = visible.enumerated().map { offset, word in
            let id = page * pageSize + offset
            let note = word == "　" ? "全形空格" : (index == 2 ? notes[id] : nil)
            return Snapshot.Candidate(id: id, text: word, note: note,
                               label: index == 2 ? ["common", "personal", "related", nil, nil, nil][id] : nil)
        }
        let pages = max(1, (words.count + pageSize - 1) / pageSize)
        let candidates = Snapshot.Candidates(items: items, page: page, pages: index >= 6 ? pages : 3, highlight: selected % pageSize,
                                             columns: [1, visible.count, 3][layout.selectedSegment],
                                             kind: index == 4 ? "emoji" : nil,
                                             title: index == 2 ? "修改「臺灣」" : nil)
        let snapshot = Snapshot(handled: true, commit: nil,
                                preedit: index == 3 ? [.init(text: "今天的天氣", style: "normal")] : nil,
                                cursor: .init(utf16: 5), suggestion: tabOnly ? "加" : (index == 3 ? "很好" : nil),
                                candidates: tabOnly ? nil : candidates, mode: "zhuyin", contextID: nil)
        CandidateSize.fontSize = sizes[size.selectedSegment]
        window.appearance = [nil, NSAppearance(named: .aqua), NSAppearance(named: .darkAqua)][theme.selectedSegment]
        panel.appearance = window.appearance
        window.contentView?.layoutSubtreeIfNeeded()
        let area = window.convertToScreen(stage.convert(stage.bounds, to: nil))
        let caret = NSRect(x: area.midX, y: area.midY, width: 1, height: 1)
        panel.show(snapshot, at: caret, composition: index == 3)
        // 先讓正式面板依螢幕決定大小，再把成品置中供檢視。
        let bounds = window.screen?.visibleFrame ?? area
        let x = min(area.midX - panel.frame.width / 2, bounds.maxX - panel.frame.width)
        let y = min(area.midY - panel.frame.height / 2, bounds.maxY - panel.frame.height)
        panel.setFrameOrigin(NSPoint(x: max(bounds.minX, x.rounded()), y: max(bounds.minY, y.rounded())))
    }

    func windowDidResize(_ notification: Notification) { refresh() }
    func windowDidChangeScreen(_ notification: Notification) { refresh() }
    func windowWillClose(_ notification: Notification) { NSApp.terminate(nil) }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let preview = Preview()
app.delegate = preview
let menu = NSMenu()
let appMenu = NSMenu()
appMenu.addItem(withTitle: "結束候選字窗預覽", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
let appMenuItem = NSMenuItem()
menu.addItem(appMenuItem)
appMenuItem.submenu = appMenu
app.mainMenu = menu
app.run()
