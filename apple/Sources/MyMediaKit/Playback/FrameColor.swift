#if os(macOS)
  import CoreGraphics

  // libmpv software output supplies RGB code values. Label only known
  // primaries and transfer functions, and fall back to sRGB for unknown sources.
  struct FrameColor {
    let name: CFString
    let hdr: Bool

    init(primaries: String?, transfer: String?) {
      switch (primaries, transfer) {
      case ("bt.2020", "pq"):
        name = CGColorSpace.itur_2100_PQ
        hdr = true
      case ("bt.2020", "hlg"):
        name = CGColorSpace.itur_2100_HLG
        hdr = true
      case ("bt.709", "bt.1886"), ("bt.709", "bt.709"):
        name = CGColorSpace.itur_709
        hdr = false
      default:
        name = CGColorSpace.sRGB
        hdr = false
      }
    }

    func mapped(_ frame: CGImage, peak: Double = 0) -> CGImage {
      guard hdr else { return frame }
      // Prefer the reported signal peak. When absent, assume 1,000-nit
      // content with a 203-nit reference white.
      let ratio = peak.isFinite && (1.0...100.0).contains(peak) ? peak : 1000.0 / 203.0
      return CGImageCreateCopyWithContentHeadroom(Float(ratio), frame) ?? frame
    }
  }
#endif
