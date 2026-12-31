import Combine
import Foundation
import SwiftUI

@MainActor final class NovelReading: ObservableObject {
  private let store: NovelStore
  let local: LocalNovel
  @Published private(set) var book: NovelCopy?
  @Published private(set) var index = 0
  @Published private(set) var failed = false
  @Published var contents = false
  private var bookmark: String { "novel.chapter." + local.id }

  init(store: NovelStore, local: LocalNovel) {
    self.store = store
    self.local = local
  }

  func load() async {
    do {
      let copy = try await store.read(local.id)
      index = copy.position(for: UserDefaults.standard.string(forKey: bookmark))
      book = copy
    } catch { failed = true }
  }

  func select(_ number: Int) -> () -> Void {
    {
      guard let book = self.book, book.chapters.indices.contains(number) else { return }
      self.index = number
      self.contents = false
      UserDefaults.standard.set(book.chapters[number].id, forKey: self.bookmark)
    }
  }

  func showContents() { contents = true }
  func closeContents() { contents = false }
}

struct NovelReader: View {
  @StateObject var state: NovelReading

  var body: some View {
    Group {
      if let book = state.book {
        let index = state.index
        let chapter = book.chapters[index]
        VStack(spacing: 0) {
          ScrollView {
            VStack(alignment: .leading, spacing: 24) {
              Text(verbatim: chapter.title).font(.title2.bold())
              Text(verbatim: chapter.body).font(.body).lineSpacing(8).textSelection(.enabled)
            }
            .frame(maxWidth: 720, alignment: .leading).padding()
          }
          .id(chapter.id)
          Divider()
          HStack {
            Button("上一章", action: state.select(index - 1)).disabled(index == 0)
            Spacer()
            Button("目录 \(index + 1) / \(book.chapters.count)", action: state.showContents)
            Spacer()
            Button("下一章", action: state.select(index + 1)).disabled(
              index + 1 == book.chapters.count)
          }
          .frame(maxWidth: 720).padding()
        }
        .sheet(isPresented: $state.contents) {
          NavigationStack {
            ScrollViewReader { proxy in
              List(Array(book.chapters.enumerated()), id: \.element.id) { number, row in
                Button(action: state.select(number)) {
                  HStack {
                    Text(verbatim: row.title)
                    if number == index { Image(systemName: "checkmark") }
                  }
                }.id(number)
              }
              .onAppear { proxy.scrollTo(index, anchor: .center) }
            }
            .navigationTitle("目录")
            .toolbar { Button("关闭", action: state.closeContents) }
          }
          #if os(macOS)
            .frame(minWidth: 380, minHeight: 420)
          #endif
        }
      } else if state.failed {
        ContentUnavailableView("本机副本无法读取，请重新下载", systemImage: "book.closed")
      } else {
        ProgressView()
      }
    }
    .navigationTitle(state.local.title)
    .task { await state.load() }
  }
}
