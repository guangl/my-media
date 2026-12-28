import MyMediaUI
import SwiftUI

struct AddSubscription: View {
  let data: SubscriptionSnapshot
  let choose: (SubscriptionKind) -> Void
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.colorScheme) private var scheme
  var body: some View {
    let active = data.choices.filter { data.kinds.contains($0.rawValue) }
    let inactive = data.choices.filter { !data.kinds.contains($0.rawValue) }
    VStack(alignment: .leading, spacing: 8) {
      Text("选择媒体类型").font(.title.bold()).accessibilityAddTraits(.isHeader)
      Text(data.people == nil ? "搜索作品，跟进更新" : "按作品或人物订阅")
        .font(.subheadline).foregroundStyle(MediaPalette.accent)
    }
    .frame(maxWidth: .infinity, minHeight: 108, alignment: .leading)
    .padding(.trailing, typeSize >= .xxLarge ? 0 : 84)
    .padding(.horizontal, 20).padding(.vertical, 10)
    .foregroundStyle(.white)
    .background(SubscriptionLandscape())
    .clipShape(.rect(cornerRadius: 20))
    .subscriptionRow(vertical: 12)
    if !active.isEmpty {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) { choices(active) }
          .frame(minWidth: CGFloat(active.count) * (typeSize.isAccessibilitySize ? 312 : 160) - 12)
        LazyVGrid(
          columns: [
            GridItem(.adaptive(minimum: typeSize.isAccessibilitySize ? 300 : 148), spacing: 12)
          ],
          spacing: 12
        ) {
          choices(active)
        }
      }.subscriptionRow()
    }
    if !inactive.isEmpty {
      Text("暂未接入 · " + inactive.map(\.label).joined(separator: "、"))
        .font(.footnote).foregroundStyle(Color.subscriptionDetail).subscriptionRow(vertical: 12)
    }
  }

  private func choices(_ active: [SubscriptionKind]) -> some View {
    ForEach(active, id: \.self) { option in
      Button {
        choose(option)
      } label: {
        VStack(alignment: .leading, spacing: 6) {
          HStack {
            Image(systemName: option.symbol)
              .font(.system(size: 22, weight: .semibold)).foregroundStyle(option.color(scheme))
              .frame(width: 44, height: 44)
              .background(option.color(scheme).opacity(0.12), in: .rect(cornerRadius: 13))
              .accessibilityHidden(true)
            Spacer()
            Image(systemName: "chevron.right").font(.caption.bold())
              .foregroundStyle(Color.subscriptionDetail).accessibilityHidden(true)
          }.padding(.bottom, 6)
          Text(option.label).font(.headline)
          Text(option.hint(people: data.people != nil)).font(.subheadline).foregroundStyle(
            Color.subscriptionDetail)
        }.frame(maxWidth: .infinity, alignment: .leading).mediaCard()
      }.buttonStyle(MediaCardButtonStyle())
    }
  }
}

extension SubscriptionKind {
  fileprivate func color(_ scheme: ColorScheme) -> Color {
    switch self {
    case .anime: .pink
    case .movie: MediaPalette.tint(scheme)
    case .series: .blue
    case .avCode: .purple
    default: .secondary
    }
  }

  fileprivate func hint(people: Bool) -> String {
    switch self {
    case .anime: "放送日历"
    case .movie: people ? "片名、导演、演员" : "按片名搜索"
    case .series: people ? "剧名、演员" : "按季订阅"
    case .avCode: people ? "番号、女优" : "精确匹配"
    default: "搜索作品"
    }
  }
}
