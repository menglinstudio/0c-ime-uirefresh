import CoreGraphics

/// macOS 將引擎的標準 18 點顯示為 16 點，大與特大維持 24、32 點。
enum CandidateSize {
    static let standard: CGFloat = 16
    /// 主執行緒讀寫：EngineSession.update(from:) 寫（open、切回 App 與每 5 秒的背景 health），面板每次顯示時讀。
    static var fontSize: CGFloat = standard
    static var scale: CGFloat { fontSize / standard }
    /// info 的 candidate_font_size；沒有或讀不懂時是標準，限制在 12～64 點（設定只有三級，這是防呆）。
    static func fontSize(from info: [String: String]) -> CGFloat {
        guard let raw = info["candidate_font_size"], let value = Double(raw), value.isFinite else { return standard }
        if value == 18 { return standard }
        return CGFloat(min(max(value, 12), 64))
    }
}
