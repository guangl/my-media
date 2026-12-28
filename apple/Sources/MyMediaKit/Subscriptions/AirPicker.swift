import SwiftUI

struct AirPicker: View {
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
    #if os(macOS)
      // A native segmented control inside a changing List row can recursively
      // rebuild the AppKit accessibility tree. Keep this selector in SwiftUI.
      HStack(spacing: 2) {
        viewOption("时间表", showWall: false)
        viewOption("海报墙", showWall: true)
      }
      .padding(3)
      .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: 9))
      .accessibilityElement(children: .contain)
      .accessibilityLabel("视图")
    #else
      Picker("视图", selection: $wall) {
        Text("时间表").tag(false)
        Text("海报墙").tag(true)
      }.labelsHidden().pickerStyle(.segmented)
    #endif
  }

  #if os(macOS)
    private func viewOption(_ label: String, showWall: Bool) -> some View {
      Button {
        wall = showWall
      } label: {
        Text(label).lineLimit(1)
          .frame(maxWidth: .infinity, minHeight: 28)
          .foregroundStyle(wall == showWall ? Color.accentColor : Color.secondary)
          .background(
            wall == showWall ? Color.accentColor.opacity(0.14) : .clear,
            in: RoundedRectangle(cornerRadius: 6)
          ).contentShape(Rectangle())
      }.buttonStyle(.plain)
        .accessibilityAddTraits(wall == showWall ? .isSelected : [])
    }
  #endif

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
                .foregroundStyle(offset == selected ? Color.accentColor : Color.secondary)
                .background(
                  offset == selected
                    ? Color.accentColor.opacity(0.14) : Color.secondary.opacity(0.06),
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
