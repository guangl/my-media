import MyMediaUI
import SwiftUI

struct DetailSynopsis: View {
  let text: String
  var previewLines = 3
  @State var expanded = false
  @State private var fullHeight: CGFloat = 0
  @State private var previewHeight: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  static func needsExpansion(full: CGFloat, preview: CGFloat) -> Bool {
    preview > 0 && full > preview + 0.5
  }

  private var preview: some View {
    Text(text).lineSpacing(5).lineLimit(previewLines).fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: .infinity, alignment: .leading)
      .onGeometryChange(for: CGFloat.self) {
        $0.size.height
      } action: {
        previewHeight = $0
      }
      .background {
        Text(text).lineSpacing(5).lineLimit(nil).fixedSize(horizontal: false, vertical: true)
          .onGeometryChange(for: CGFloat.self) {
            $0.size.height
          } action: {
            fullHeight = $0
          }
          .hidden()
      }
  }

  var body: some View {
    if !text.isEmpty {
      VStack(alignment: .leading, spacing: 6) {
        if Self.needsExpansion(full: fullHeight, preview: previewHeight) {
          Button(action: toggle) {
            Label(expanded ? "收起" : "显示全部", systemImage: expanded ? "chevron.up" : "chevron.down")
              .font(.subheadline.weight(.semibold)).foregroundStyle(.tint)
              .frame(minWidth: 90, minHeight: 24, alignment: .leading).contentShape(Rectangle())
          }.buttonStyle(MediaButtonStyle(.inline))
        }
        if expanded {
          Text(text).lineSpacing(5).lineLimit(nil).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
            .background { preview.hidden().accessibilityHidden(true) }
        } else {
          preview
        }
      }
    }
  }

  private func toggle() {
    withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) { expanded.toggle() }
  }
}
