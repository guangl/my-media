import MediaPlayerCore
import SwiftUI

struct ScriptCaptions: View {
  let window: SubtitleWindow
  let time: Double
  let video: CGSize
  var body: some View {
    Canvas { context, size in
      guard size.width > 0, size.height > 0 else { return }
      for cue in window.cues where cue.range.contains(time) {
        guard let style = cue.style else { continue }
        let aspect =
          video.width > 0 && video.height > 0
          ? video.width / video.height : style.canvas.width / style.canvas.height
        let width = min(size.width, size.height * aspect)
        let height = width / aspect
        let positionInScript = style.point(
          at: time - cue.range.lowerBound, duration: cue.range.upperBound - cue.range.lowerBound)
        let position = CGPoint(
          x: (size.width - width) / 2 + positionInScript.x * width / style.canvas.width,
          y: (size.height - height) / 2 + positionInScript.y * height / style.canvas.height)
        let anchor = UnitPoint(
          x: Double((style.alignment - 1) % 3) / 2, y: 1 - Double((style.alignment - 1) / 3) / 2)
        let color = Color(
          red: Double(style.color & 255) / 255, green: Double(style.color >> 8 & 255) / 255,
          blue: Double(style.color >> 16 & 255) / 255)
        let text = Text(verbatim: cue.text).font(
          .system(
            size: min(240, max(8, height * style.size / style.canvas.height)),
            weight: style.bold ? .bold : .regular)
        ).italic(style.italic)
        for deltaX in [-1.0, 1.0] {
          for deltaY in [-1.0, 1.0] {
            context.draw(
              text.foregroundColor(.black),
              at: CGPoint(x: position.x + deltaX, y: position.y + deltaY),
              anchor: anchor)
          }
        }
        context.draw(text.foregroundColor(color), at: position, anchor: anchor)
      }
    }.allowsHitTesting(false)
  }
}
