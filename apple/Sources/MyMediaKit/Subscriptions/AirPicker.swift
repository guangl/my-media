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
      Button("上一季", systemImage: "chevron.left") { choose(season - 1) }
        .buttonStyle(MediaButtonStyle(.icon)).disabled(season == -1)
      Menu {
        ForEach(-1...1, id: \.self) { offset in
          Button(schedule.label(offset) + " · " + ["上一季", "当季", "下一季"][offset + 1]) {
            choose(offset)
          }
        }
      } label: {
        Label(schedule.label(season), systemImage: "calendar").fixedSize()
      }.buttonStyle(.borderless)
      Button("下一季", systemImage: "chevron.right") { choose(season + 1) }
        .buttonStyle(MediaButtonStyle(.icon)).disabled(season == 1)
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
      .font(.subheadline)
      if !wall {
        let accent = MediaPalette.link(custom, scheme: scheme)
        HStack(spacing: 4) {
          ForEach(0..<7, id: \.self) { offset in
            let day = schedule.weekday(offset)
            Button {
              selected = offset
            } label: {
              VStack(spacing: 5) {
                Text(offset == 0 && season == 0 ? "今天" : AirSchedule.weekdayLabel(day))
                  .font(.caption.weight(.medium))
                if season == 0 {
                  Text(schedule.number(offset)).font(.title3.bold().monospacedDigit())
                }
                let count = listings.on(day).count
                if !listings.shows.isEmpty {
                  Text(count > 0 ? "\(count) 部" : "—").font(.caption2)
                }
              }.lineLimit(1).minimumScaleFactor(0.75)
                .frame(maxWidth: .infinity, minHeight: 44).padding(.vertical, 7)
                .foregroundStyle(offset == selected ? accent : Color.subscriptionDetail)
                .background(
                  offset == selected ? accent.opacity(0.13) : .clear,
                  in: RoundedRectangle(cornerRadius: 10)
                )
                .overlay(alignment: .bottom) {
                  if offset == selected { Capsule().fill(accent).frame(width: 22, height: 3) }
                }.contentShape(Rectangle())
            }.buttonStyle(MediaCardButtonStyle())
              .accessibilityAddTraits(offset == selected ? .isSelected : [])
              .accessibilityLabel(Text(dayLabel(offset, weekday: day)))
          }
        }.padding(5).background(.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 14))
      }
    }
  }
}
