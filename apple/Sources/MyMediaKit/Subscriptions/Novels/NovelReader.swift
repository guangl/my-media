import SwiftUI

struct NovelReader: View {
  let store: NovelStore
  let local: LocalNovel
  @State private var book: NovelCopy?
  @State private var index = 0
  @State private var failed = false
  @State private var contents = false
  private var bookmark: String { "novel.chapter." + local.id }

  var body: some View {
    Group {
      if let book {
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
            Button("上一章") { index -= 1 }.disabled(index == 0)
            Spacer()
            Button("目录 \(index + 1) / \(book.chapters.count)") { contents = true }
            Spacer()
            Button("下一章") { index += 1 }.disabled(index + 1 == book.chapters.count)
          }
          .frame(maxWidth: 720).padding()
        }
        .onChange(of: index) {
          UserDefaults.standard.set(book.chapters[index].id, forKey: bookmark)
        }
        .sheet(isPresented: $contents) {
          NavigationStack {
            ScrollViewReader { proxy in
              List(Array(book.chapters.enumerated()), id: \.element.id) { number, row in
                Button {
                  index = number
                  contents = false
                } label: {
                  HStack {
                    Text(verbatim: row.title)
                    if number == index { Image(systemName: "checkmark") }
                  }
                }.id(number)
              }
              .onAppear { proxy.scrollTo(index, anchor: .center) }
            }
            .navigationTitle("目录")
            .toolbar { Button("关闭") { contents = false } }
          }
          #if os(macOS)
            .frame(minWidth: 380, minHeight: 420)
          #endif
        }
      } else if failed {
        ContentUnavailableView("本机副本无法读取，请重新下载", systemImage: "book.closed")
      } else {
        ProgressView()
      }
    }
    .navigationTitle(local.title)
    .task {
      do {
        let copy = try await store.read(local.id)
        index = copy.position(for: UserDefaults.standard.string(forKey: bookmark))
        book = copy
      } catch { failed = true }
    }
  }
}
