import SwiftUI

#if os(iOS)
  import AVKit
  import MediaPlayer
#endif

struct PhoneHeaderLayout {
  static let margin: CGFloat = 16
  let width: CGFloat
  // Leave room for the clock and a gap on each side.
  var sideWidth: CGFloat { max(0, (width - 144) / 2) }
  var showsClock: Bool { sideWidth >= 140 }
  var showsPercent: Bool { sideWidth >= 164 }
  var sliderWidth: CGFloat {
    // Without the clock the volume controls can use the whole remaining row.
    let available = showsClock ? sideWidth : width - 156
    return min(108, max(0, available - 44 - (showsPercent ? 56 : 0)))
  }

  static func centeredTrack(_ track: CGRect, in bounds: CGRect) -> CGRect {
    track.offsetBy(dx: 0, dy: bounds.midY - track.midY)
  }
}

#if os(iOS)
  struct PhoneOutputVolume: View {
    let model: PlayerModel
    let layout: PhoneHeaderLayout
    @Binding var interaction: Date
    @State private var muted = false
    @State private var level = AVAudioSession.sharedInstance().outputVolume

    var body: some View {
      HStack(spacing: 0) {
        if layout.showsPercent {
          Text(level.formatted(.percent.precision(.fractionLength(0))))
            .font(.system(size: 16).monospacedDigit()).frame(width: 56)
        }
        if layout.sliderWidth >= 44 {
          SystemVolumeSlider().frame(width: layout.sliderWidth, height: 44)
        }
        Button(
          muted ? "取消播放器静音" : "播放器静音",
          systemImage: muted || level == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill"
        ) {
          model.native.isMuted.toggle()
          interaction = Date()
        }.frame(width: 44, height: 44).disabled(model.audio == "no")
      }
      .onReceive(model.native.publisher(for: \.isMuted)) { muted = $0 }
      .onChange(of: level) { _, _ in interaction = Date() }
      .onReceive(AVAudioSession.sharedInstance().publisher(for: \.outputVolume)) { level = $0 }
    }
  }

  private final class CenteredVolumeView: MPVolumeView {
    override func volumeSliderRect(forBounds bounds: CGRect) -> CGRect {
      PhoneHeaderLayout.centeredTrack(super.volumeSliderRect(forBounds: bounds), in: bounds)
    }
  }

  private struct SystemVolumeSlider: UIViewRepresentable {
    func makeUIView(context: Context) -> MPVolumeView {
      let slider = CenteredVolumeView()
      slider.tintColor = .white
      // Keep the system volume gesture and show only the filled track.
      let clearThumb = UIGraphicsImageRenderer(size: CGSize(width: 1, height: 1)).image { _ in }
      slider.setVolumeThumbImage(clearThumb, for: .normal)
      slider.setVolumeThumbImage(clearThumb, for: .highlighted)
      return slider
    }

    func updateUIView(_ uiView: MPVolumeView, context: Context) {}
  }
#endif
