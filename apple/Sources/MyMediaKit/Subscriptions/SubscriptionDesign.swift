import Foundation
import MyMediaUI
import SwiftUI

extension Color {
  // Keep smaller secondary labels readable on both the page and card surfaces.
  static var subscriptionDetail: Self { .primary.opacity(0.7) }
}

extension EnvironmentValues {
  @Entry fileprivate var subscriptionWidth: CGFloat = 0
}

private struct SubscriptionListStyle: ViewModifier {
  @Environment(\.colorScheme) private var scheme
  @Environment(\.mediaTint) private var custom

  let limit: CGFloat
  @State private var width: CGFloat = 0

  func body(content: Content) -> some View {
    content.listStyle(.plain)
      .environment(\.subscriptionWidth, width)
      .onGeometryChange(for: CGFloat.self) {
        min(limit, max(0, $0.size.width - 40))
      } action: {
        width = $0
      }
      .scrollContentBackground(.hidden)
      .background(MediaPalette.surface(scheme))
      .tint(MediaPalette.link(custom, scheme: scheme))
      .scrollDismissesKeyboard(.interactively)
  }
}

extension View {
  func subscriptionList(limit: CGFloat = 960) -> some View {
    modifier(SubscriptionListStyle(limit: limit))
  }

  func subscriptionRow(vertical: CGFloat = 6, limit: CGFloat = 960) -> some View {
    frame(maxWidth: limit, alignment: .leading)
      .frame(maxWidth: .infinity, alignment: .center)
      .listRowInsets(EdgeInsets(top: vertical, leading: 16, bottom: vertical, trailing: 16))
      .listRowBackground(Color.clear)
      .listRowSeparator(.hidden)
  }
}

struct SubscriptionHeading: View {
  let title: String
  let count: String
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
      : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 10))
    layout {
      Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
      Text(count).font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
    }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 10).subscriptionRow()
  }
}

struct SubscriptionQueryBar: View {
  let placeholder: String
  @Binding var text: String
  var confidential = false
  var searching = false
  var canSubmit = false
  var submit: (() -> Void)?
  @FocusState private var focused: Bool
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .trailing, spacing: 10))
      : AnyLayout(HStackLayout(spacing: 10))
    layout {
      MediaSearchField(
        placeholder, text: $text, loading: searching, focus: $focused,
        icon: "magnifyingglass"
      )
      .autocorrectionDisabled()
      .privacySensitive(confidential || submit == nil)
      .onSubmit(search)
      if submit != nil {
        Button("搜索", action: search)
          .buttonStyle(MediaButtonStyle(.primary)).fixedSize()
          .disabled(!canSubmit || searching)
      }
    }
  }

  private func search() {
    guard canSubmit, !searching else { return }
    #if os(iOS)
      focused = false
    #endif
    submit?()
  }
}

struct SubscriptionMonogram: View {
  let name: String
  let scope: PersonScope
  @Environment(\.colorScheme) private var scheme

  private var color: Color {
    switch scope.role {
    case .director: .indigo
    case .actress: .purple
    case .actor: MediaPalette.tint(scheme)
    }
  }

  var body: some View {
    Text(String(name.prefix(1)).uppercased())
      .font(.system(size: 19, weight: .semibold))
      .foregroundStyle(scheme == .dark ? .white : .primary)
      .frame(width: 48, height: 48)
      .background(color.opacity(scheme == .dark ? 0.35 : 0.14).gradient, in: Circle())
      .overlay(Circle().strokeBorder(color.opacity(0.15)))
      .accessibilityHidden(true)
  }
}

struct SubscriptionWorkCard: View {
  let item: SubscriptionSnapshot.Item
  let address: String
  let show: SubscriptionShow?
  @Environment(\.dynamicTypeSize) private var typeSize

  private var tint: Color {
    switch item.status {
    case "异常", "待补齐": .orange
    case "订阅中", "已完成": .green
    case "下载中": .accentColor
    default: .secondary
    }
  }

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
      : AnyLayout(HStackLayout(spacing: 12))
    layout {
      let symbol = item.kind.flatMap(SubscriptionKind.init)?.symbol ?? "photo"
      SubscriptionThumbnail(
        url: item.localPoster(at: address) ?? item.thumbnail, symbol: symbol, show: show,
        jacket: item.privateItem)
      VStack(alignment: .leading, spacing: 6) {
        HStack {
          Text(item.typeName).foregroundStyle(Color.subscriptionDetail)
          Spacer(minLength: 4)
          HStack(spacing: 5) {
            Circle().fill(tint).frame(width: 7, height: 7)
            Text(item.status).fontWeight(.medium)
          }.padding(.horizontal, 8).padding(.vertical, 3)
            .background(tint.opacity(0.13), in: Capsule())
        }.font(.caption)
        Text(item.title).font(.title2.bold()).fixedSize(horizontal: false, vertical: true)
          .privacySensitive(item.privateItem)
        layout {
          Text(item.progress).monospacedDigit()
          if item.updated > 0 {
            Text(
              Date(timeIntervalSince1970: item.updated).formatted(.dateTime.month().day()) + " 更新")
          }
        }.font(.caption).foregroundStyle(Color.subscriptionDetail)
        if let fraction = subscriptionFraction(item.progress) {
          GeometryReader { bounds in
            Capsule().fill(tint).frame(width: bounds.size.width * fraction)
          }.frame(height: 5).background(.quaternary, in: Capsule())
            .accessibilityHidden(true)
        }
      }
    }.accessibilityElement(children: .combine)
  }
}

// Each List row owns its posters. Scrolling can recycle one row at a time.
struct SubscriptionPosterGrid<Item, ID: Hashable, Cell: View>: View {
  let items: [Item]
  let id: KeyPath<Item, ID>
  var horizontalCards = false
  @ViewBuilder let cell: (Item) -> Cell
  @Environment(\.cinemaStyle) private var style
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.subscriptionWidth) private var width

  var body: some View {
    let spacing: CGFloat = horizontalCards ? 16 : CGFloat(style.spacing)
    let minimum =
      typeSize.isAccessibilitySize
      ? 220 : max(126, PosterLayout().preferredWidth(style.posterWidth))
    let columns =
      horizontalCards
      ? subscriptionColumns(width, large: typeSize >= .xxLarge)
      : max(1, Int((width + spacing) / (CGFloat(minimum) + spacing)))
    let rows = stride(from: 0, to: items.count, by: columns).map {
      items[$0..<min($0 + columns, items.count)]
    }
    ForEach(rows, id: \.startIndex) { row in
      HStack(alignment: .top, spacing: spacing) {
        ForEach(row, id: id) { item in
          cell(item).frame(minWidth: 0, maxWidth: .infinity)
        }
        ForEach(0..<(columns - row.count), id: \.self) { _ in
          Color.clear.frame(minWidth: 0, maxWidth: .infinity).frame(height: 1)
        }
      }.subscriptionRow(vertical: spacing / 2, limit: horizontalCards ? 1296 : 960)
    }
  }
}

func subscriptionColumns(_ width: CGFloat, large: Bool) -> Int {
  if large { return 1 }
  return width >= 1080 ? 3 : width >= 700 ? 2 : 1
}

struct SubscriptionPoster: View {
  let item: SubscriptionSnapshot.Item
  let address: String
  let show: SubscriptionShow?
  let transfer: SubscriptionJob?
  let selected: Bool
  let selecting: Bool
  @Environment(\.colorScheme) private var scheme
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var hovered = false

  private var tint: Color {
    switch item.status {
    case "异常": .red
    case "待补齐", "补齐排队中": scheme == .dark ? Color(red: 1, green: 0.79, blue: 0.5) : .brown
    case "订阅中", "已完成":
      if scheme == .dark {
        Color(red: 0.36, green: 0.88, blue: 0.75)
      } else {
        Color(red: 0, green: 0.42, blue: 0.31)
      }
    case "下载中": MediaPalette.tint(scheme)
    default: .secondary
    }
  }

  private var cover: some View {
    ArtworkFrame(aspect: 76.0 / 108, radius: 10) {
      SubscriptionPosterImage(
        title: item.title,
        original: item.localPoster(at: address)
          ?? SubscriptionThumbnail.trustedURL(show?.poster, kind: item.kind),
        preview: item.thumbnail ?? SubscriptionThumbnail.trustedURL(show?.image, kind: item.kind),
        jacket: item.privateItem)
    }.frame(width: 76, height: 108).accessibilityHidden(true)
      .overlay(alignment: .topLeading) {
        if selecting {
          Image(systemName: selected ? "checkmark.circle.fill" : "circle")
            .font(.title2).foregroundStyle(.white).padding(4).background(
              .black.opacity(0.65), in: Circle()
            ).padding(4)
        }
      }
  }

  #if os(macOS)
    private let titleFont = Font.system(size: 16, weight: .semibold)
    private let detailFont = Font.body
  #else
    private let titleFont = Font.body.weight(.semibold)
    private let detailFont = Font.subheadline
  #endif

  @ViewBuilder private var details: some View {
    if item.status == "异常" {
      Text(item.hint ?? "下载异常").foregroundStyle(tint).lineLimit(3)
    } else if item.status == "下载中", let transfer {
      let fraction = min(1, max(0, transfer.progress))
      Text(transfer.progressText)
      Capsule().fill(Color.primary.opacity(0.12)).frame(height: 5)
        .overlay(alignment: .leading) {
          GeometryReader { proxy in
            Capsule().fill(tint).frame(width: proxy.size.width * fraction)
          }
        }.accessibilityHidden(true)
    } else {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 6) {
          Text(item.progressLabel).fixedSize()
          Spacer(minLength: 0)
          updated.fixedSize()
        }
        VStack(alignment: .leading, spacing: 4) {
          Text(item.progressLabel)
          updated
        }
      }
    }
    if let subtitle = item.subtitleLabel { Text(subtitle) }
  }

  @ViewBuilder private var updated: some View {
    if item.updated > 0 {
      let date = Date(timeIntervalSince1970: item.updated)
      Text(
        date.formatted(
          .verbatim(
            "\(month: .defaultDigits)/\(day: .defaultDigits)", timeZone: .current,
            calendar: .current)) + " 更新")
    }
  }

  var body: some View {
    let layout =
      typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 15))
    let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
    layout {
      cover
      VStack(alignment: .leading, spacing: 10) {
        HStack(spacing: 4) {
          Text(item.typeName).foregroundStyle(Color.subscriptionDetail)
          Spacer(minLength: 0)
          HStack(spacing: 6) {
            Circle().fill(tint).frame(width: 7, height: 7)
            Text(transfer?.displayStatus(item.status) ?? item.status).foregroundStyle(tint)
          }.padding(.horizontal, 9).padding(.vertical, 4).background(
            tint.opacity(0.10), in: Capsule())
        }.font(detailFont)
        Text(item.title).font(titleFont)
          .lineLimit(typeSize.isAccessibilitySize ? nil : 2).fixedSize(
            horizontal: false, vertical: true)
        details.font(detailFont.monospacedDigit()).foregroundStyle(Color.subscriptionDetail)
      }
    }
    .padding(14).frame(maxWidth: .infinity, minHeight: 140, alignment: .leading)
    .background(scheme == .dark ? Color(red: 0.102, green: 0.12, blue: 0.16) : .white, in: shape)
    .overlay(
      shape.strokeBorder(
        selected || hovered ? MediaPalette.tint(scheme) : Color.primary.opacity(0.14),
        lineWidth: selected ? 2 : 1)
    )
    .contentShape(shape).onHover { hovered = $0 }
    .accessibilityElement(children: .combine).accessibilityAddTraits(selected ? .isSelected : [])
    .privacySensitive(item.privateItem)
  }
}
