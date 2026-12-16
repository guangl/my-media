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

  private var moreLabel: some View {
    Text("显示全部").font(.subheadline.weight(.semibold)).fixedSize()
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
      if expanded {
        VStack(alignment: .trailing, spacing: 0) {
          Text(text).lineSpacing(5).lineLimit(nil).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
          Button("收起") { toggle() }.font(.subheadline.weight(.semibold))
            .frame(minHeight: 36).buttonStyle(.borderless)
        }
      } else {
        let truncated = Self.needsExpansion(full: fullHeight, preview: previewHeight)
        preview
          #if os(macOS)
            .mask {
              VStack(spacing: 0) {
                Color.white
                if truncated {
                  HStack(spacing: 0) {
                    Color.white
                    LinearGradient(
                      colors: [.white, .clear], startPoint: .leading, endPoint: .trailing
                    )
                    .frame(width: 24)
                    moreLabel.padding(.leading, 4).padding(.top, 3).hidden()
                  }.fixedSize(horizontal: false, vertical: true)
                }
              }
            }
          #else
            .overlay(alignment: .bottomTrailing) {
              if truncated {
                // Fade only the end of the last line, including over a custom wallpaper.
                moreLabel.padding(.leading, 28).padding(.top, 3)
                .hidden().background {
                  HStack(spacing: 0) {
                    LinearGradient(
                      colors: [.clear, .black], startPoint: .leading, endPoint: .trailing
                    )
                    .frame(width: 24)
                    Color.black
                  }
                }.blendMode(.destinationOut).accessibilityHidden(true)
              }
            }
            .compositingGroup()
          #endif
          .overlay(alignment: .bottomTrailing) {
            if truncated {
              Button {
                toggle()
              } label: {
                moreLabel.foregroundStyle(.tint).padding(.top, 20).contentShape(Rectangle())
              }.buttonStyle(.plain)
            }
          }
      }
    }
  }

  private func toggle() {
    withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) { expanded.toggle() }
  }
}
