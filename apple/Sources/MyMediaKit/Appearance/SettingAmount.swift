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

typealias SettingAmount = MediaAmount
