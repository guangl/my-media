import MyMediaUI
import SwiftUI

func ratePicker(_ label: String, _ value: Binding<Double>)
  -> some View
{
  Picker(label, selection: value) {
    ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { speed in
      Text(speed.formatted() + "×").tag(speed)
    }
  }
}

struct SettingAmount: View {
  let title: String
  @Binding var value: Int
  let range: ClosedRange<Int>
  let unit: String
  let choices: [Int]

  init(
    _ title: String, _ value: Binding<Int>, _ range: ClosedRange<Int>, _ unit: String,
    _ choices: [Int]
  ) {
    self.title = title
    _value = value
    self.range = range
    self.unit = unit
    self.choices = choices
  }

  private func adjust(_ delta: Int) -> some View {
    let next = value + delta
    return Button {
      value = next
    } label: {
      Image(systemName: delta > 0 ? "plus" : "minus")
        .font(.body.weight(.medium)).frame(width: 30, height: 28)
        .background(.tint.opacity(0.08), in: .rect(cornerRadius: 8))
        .contentShape(Rectangle())
    }.disabled(!range.contains(next))
      .accessibilityLabel((delta > 0 ? "增加" : "减少") + title)
  }

  var body: some View {
    MediaSettingRow(title) {
      HStack(alignment: .center, spacing: 6) {
        adjust(-1)
        Menu {
          ForEach(choices, id: \.self) { amount in
            Button("\(amount) \(unit)") { value = amount }
          }
        } label: {
          Text("\(value) \(unit)").monospacedDigit().frame(minWidth: 54)
            .padding(.horizontal, 17).frame(height: 28)
            .overlay(alignment: .trailing) {
              Image(systemName: "chevron.down").font(.caption2.bold()).padding(.trailing, 4)
            }.contentShape(Rectangle())
        }.menuIndicator(.hidden).fixedSize().accessibilityLabel(title + "常用值").accessibilityValue(
          "\(value) \(unit)")
        adjust(1)
      }.buttonStyle(.plain).foregroundStyle(.tint)
    }
  }
}

#if os(iOS)
  struct SkipModePicker: View {
    let title: String
    @AppStorage private var mode: String
    init(title: String, key: String) {
      self.title = title
      _mode = AppStorage(wrappedValue: "server", "skipMode." + key)
    }
    var body: some View {
      Picker(title, selection: $mode) {
        Text("跟随媒体库").tag("server")
        Text("关闭").tag("off")
        Text("手动跳过").tag("manual")
        Text("自动跳过").tag("auto")
        Text("首集保留").tag("first")
      }
    }
  }
#endif
