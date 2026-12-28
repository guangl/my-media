import SwiftUI

/// Integer preference with single-step adjustments, presets and exact entry.
public struct MediaAmount: View {
  private let title: String
  @Binding private var value: Int
  private let range: ClosedRange<Int>
  private let unit: String
  private let step: Int
  let choices: [Int]
  @State private var editing = false
  @State private var draft = ""
  @Environment(\.mediaTint) private var custom
  @Environment(\.colorScheme) private var scheme

  public init(
    _ title: String, _ value: Binding<Int>, _ range: ClosedRange<Int>, _ unit: String,
    _ choices: [Int], step: Int = 1
  ) {
    precondition(step > 0)
    self.step = step
    self.title = title
    _value = value
    self.range = range
    self.unit = unit
    var seen = Set<Int>()
    self.choices = choices.filter {
      Self.valid($0, in: range, step: step) && seen.insert($0).inserted
    }
  }

  private static func valid(_ amount: Int, in range: ClosedRange<Int>, step: Int) -> Bool {
    guard range.contains(amount) else { return false }
    let distance = UInt(bitPattern: amount) &- UInt(bitPattern: range.lowerBound)
    return distance.isMultiple(of: UInt(step))
  }

  func parsed(_ text: String) -> Int? {
    guard let amount = Int(text.trimmingCharacters(in: .whitespacesAndNewlines)),
      Self.valid(amount, in: range, step: step)
    else { return nil }
    return amount
  }

  func next(_ delta: Int) -> Int? {
    let (offset, invalid) = delta.multipliedReportingOverflow(by: step)
    guard !invalid else { return nil }
    let (amount, overflow) = value.addingReportingOverflow(offset)
    return !overflow && range.contains(amount) ? amount : nil
  }

  private func formatted(_ amount: Int) -> String {
    unit.isEmpty ? String(amount) : "\(amount) \(unit)"
  }

  private func adjust(_ delta: Int) -> some View {
    let label = (delta > 0 ? "增加" : "减少") + title
    return Button {
      if let amount = next(delta) { value = amount }
    } label: {
      Label(label, systemImage: delta > 0 ? "plus" : "minus")
        .labelStyle(.iconOnly).font(.callout.weight(.semibold))
        .frame(minWidth: MediaMetrics.height, minHeight: MediaMetrics.height)
    }.buttonStyle(MediaCardButtonStyle(focus: .outline(radius: 9, inset: 2)))
      .disabled(next(delta) == nil).help(label)
      .accessibilityValue(formatted(value))
  }

  private var presets: some View {
    Menu {
      ForEach(choices, id: \.self) { amount in
        Button {
          value = amount
        } label: {
          if amount == value {
            Label(formatted(amount), systemImage: "checkmark")
          } else {
            Text(formatted(amount))
          }
        }
      }
      if !choices.isEmpty { Divider() }
      Button("自定数值…") {
        draft = String(value)
        editing = true
      }
    } label: {
      HStack(spacing: 6) {
        Text(formatted(value)).monospacedDigit().foregroundStyle(.primary)
        Image(systemName: "chevron.down").font(.caption2.bold())
      }.padding(.horizontal, 8)
        .frame(minWidth: 84, minHeight: MediaMetrics.height).contentShape(Rectangle())
    }
    #if os(macOS)
      .menuStyle(.button)
    #endif
    .menuIndicator(.hidden).buttonStyle(.plain)
    .mediaKeyboardFocus(.outline(radius: 9, inset: 2))
    .accessibilityLabel(title + "常用值").accessibilityValue(formatted(value))
  }

  public var body: some View {
    let tint = MediaPalette.link(custom, scheme: scheme)
    MediaSettingRow(title) {
      HStack(spacing: 0) {
        adjust(-1)
        Divider().frame(height: 16)
        presets
        Divider().frame(height: 16)
        adjust(1)
      }.foregroundStyle(tint).tint(tint).mediaFieldSurface()
    }.alert(title, isPresented: $editing) {
      TextField(unit, text: $draft)
        #if os(iOS)
          .keyboardType(range.lowerBound < 0 ? .numbersAndPunctuation : .numberPad)
        #endif
      Button("取消", role: .cancel) {}
      Button("确定") {
        if let amount = parsed(draft) { value = amount }
      }.disabled(parsed(draft) == nil)
    } message: {
      if step == 1 {
        Text("请输入 \(range.lowerBound) 到 \(formatted(range.upperBound)) 之间的整数。")
      } else {
        Text(
          "从 \(formatted(range.lowerBound)) 起，每次增加 \(formatted(step))，最多 \(formatted(range.upperBound))。"
        )
      }
    }
  }
}
