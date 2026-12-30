import AVFoundation
import MediaPlayerCore
import SwiftUI

#if os(iOS)
  import UIKit

  struct MatroskaSurface: UIViewRepresentable {
    let player: MatroskaPlayer
    final class Surface: UIView {
      override func layoutSubviews() {
        super.layoutSubviews()
        layer.sublayers?.first?.frame = bounds
      }
    }
    func makeUIView(context: Context) -> Surface {
      let view = Surface()
      view.layer.addSublayer(player.display)
      return view
    }
    func updateUIView(_ view: Surface, context: Context) {
      player.display.frame = view.bounds
    }
  }
#else
  import AppKit

  struct MatroskaSurface: NSViewRepresentable {
    let player: MatroskaPlayer
    func makeNSView(context: Context) -> NSView {
      let view = NSView()
      view.layer = player.display
      view.wantsLayer = true
      return view
    }
    func updateNSView(_ view: NSView, context: Context) {}
  }
#endif
