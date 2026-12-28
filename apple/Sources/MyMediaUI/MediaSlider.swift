import SwiftUI

/// A native slider with a stable, localized readout. Formatting only affects
/// the displayed and spoken value, so a continuous binding keeps its precision.
public struct MediaSlider: View {
  private let title: String
  @Binding private var value: Double
  private let range: ClosedRange<Double>
  private let step: Double?
  private let unit: String
  private let fractionDigits: Int
  private let displayScale: Double
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.isEnabled) private var enabled
  @Environment(\.locale) private var locale

  public init(
    _ title: String, value: Binding<Double>, in range: ClosedRange<Double> = 0...1,
    step: Double? = nil, unit: String = "", fractionDigits: Int? = nil, displayScale: Double = 1
  ) {
    self.title = title
    _value = value
    self.range = range
    self.step = step.flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
    self.unit = unit
    let increment = (self.step ?? (range.upperBound - range.lowerBound) / 100) * displayScale
    let origin = range.lowerBound * displayScale
    self.fractionDigits = max(0, fractionDigits ?? max(Self.digits(origin), Self.digits(increment)))
    self.displayScale = displayScale
  }

  /// Include the starting offset and ignore floating point noise from scaling.
  private static func digits(_ number: Double) -> Int {
    var value = number
    for digits in 0..<15 {
      if abs(value - value.rounded()) <= 4 * value.ulp { return digits }
      value *= 10
    }
    return 15
  }

  private var accent: Color { MediaPalette.link(custom, scheme: scheme) }

  private var current: Double {
    value.isFinite ? min(range.upperBound, max(range.lowerBound, value)) : range.lowerBound
  }

  func formatted(_ amount: Double, locale: Locale) -> String {
    let number = (amount * displayScale).formatted(
      .number.locale(locale).precision(.fractionLength(fractionDigits)))
    if unit.isEmpty { return number }
    return number + (unit == "%" ? "" : " ") + unit
  }

  private var readout: some View {
    ZStack(alignment: .trailing) {
      // Reserve the widest endpoint so a change of digit count never moves the thumb.
      Text(formatted(range.lowerBound, locale: locale)).hidden()
      Text(formatted(range.upperBound, locale: locale)).hidden()
      Text(formatted(current, locale: locale))
    }
    .font(.callout.weight(.medium)).monospacedDigit()
    .foregroundStyle(accent).padding(.horizontal, 8).padding(.vertical, 4)
    .background(accent.opacity(0.09), in: .rect(cornerRadius: 7))
    .opacity(enabled && range.lowerBound < range.upperBound ? 1 : 0.45).accessibilityHidden(true)
  }

  private var track: some View {
    Group {
      if range.lowerBound == range.upperBound {
        Slider(value: .constant(0.0)).disabled(true)
      } else if let step {
        Slider(value: $value, in: range, step: step)
      } else {
        Slider(value: $value, in: range)
      }
    }
    .labelsHidden().tint(accent)
    #if os(macOS)
      // AppKit otherwise replaces even an explicit tint with gray in inactive windows.
      .environment(\.appearsActive, true)
    #endif
    .mediaKeyboardFocus(.outline(radius: .infinity, inset: -3))
    .accessibilityLabel(title)
    .accessibilityValue(formatted(current, locale: locale))
    .frame(minHeight: MediaMetrics.height)
  }

  public var body: some View {
    let label = Text(title).accessibilityHidden(true)
    ViewThatFits(in: .horizontal) {
      if !typeSize.isAccessibilitySize {
        HStack(spacing: 12) {
          label.fixedSize()
          track.frame(minWidth: 126)
          readout.fixedSize()
        }
      }
      VStack(alignment: .leading, spacing: 2) {
        ViewThatFits(in: .horizontal) {
          HStack(spacing: 8) {
            label.fixedSize()
            Spacer(minLength: 0)
            readout.fixedSize()
          }
          VStack(alignment: .leading, spacing: 4) {
            label
            readout
          }.fixedSize(horizontal: false, vertical: true)
        }
        track
      }
    }
  }
}
