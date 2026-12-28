import MyMediaUI
import SwiftUI

struct AirPicker: View {
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom
  let schedule: AirSchedule
  let listings: AirListings
  @Binding var season: Int
  @Binding var wall: Bool
  @Binding var selected: Int
  private func choose(_ offset: Int) {
    season = offset
    selected = 0
  }
  private var seasonControls: some View {
    HStack(spacing: 2) {
      Button {
        choose(season - 1)
      } label: {
        Label("上一季", systemImage: "chevron.left").labelStyle(.iconOnly)
          .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
      }.disabled(season == -1)
      Menu {
        ForEach(-1...1, id: \.self) { offset in
          Button(schedule.label(offset) + " · " + ["上一季", "当季", "下一季"][offset + 1]) {
            choose(offset)
          }
        }
      } label: {
        Label(schedule.label(season), systemImage: "calendar").fixedSize()
      }
      Button {
        choose(season + 1)
      } label: {
        Label("下一季", systemImage: "chevron.right").labelStyle(.iconOnly)
          .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
      }.disabled(season == 1)
    }
  }

  private var viewPicker: some View {
    MediaChoiceGroup("视图", selection: $wall, options: [(false, "时间表"), (true, "海报墙")])
  }

  private func dayLabel(_ offset: Int, weekday: Int) -> String {
    let date = season == 0 ? schedule.number(offset) + "日，" : ""
    return date + AirSchedule.weekdayLabel(weekday) + "，\(listings.on(weekday).count) 部"
  }

  var body: some View {
    VStack(spacing: 12) {
      ViewThatFits(in: .horizontal) {
        HStack {
          seasonControls
          Spacer()
          viewPicker.frame(width: 150)
        }
        VStack(spacing: 10) {
          seasonControls
          viewPicker
        }
      }
      .buttonStyle(.borderless)
      .font(.subheadline)
      if !wall {
        let accent = MediaPalette.fill(custom, scheme: scheme)
        let ink = MediaPalette.ink(for: custom, scheme: scheme)
        HStack(spacing: 4) {
          ForEach(0..<7, id: \.self) { offset in
            let day = schedule.weekday(offset)
            Button {
              selected = offset
            } label: {
              VStack(spacing: 4) {
                Text(offset == 0 && season == 0 ? "今天" : AirSchedule.weekdayLabel(day))
                  .font(.caption)
                if season == 0 { Text(schedule.number(offset)).font(.headline.monospacedDigit()) }
                Text("\(listings.on(day).count)部").font(.caption2)
              }.frame(maxWidth: .infinity).padding(.vertical, 8)
                .foregroundStyle(offset == selected ? ink : Color.secondary)
                .background(
                  offset == selected ? accent : Color.secondary.opacity(0.06),
                  in: RoundedRectangle(cornerRadius: 8))
            }.buttonStyle(.plain)
              .accessibilityAddTraits(offset == selected ? .isSelected : [])
              .accessibilityLabel(Text(dayLabel(offset, weekday: day)))
          }
        }
      }
    }
  }
}
