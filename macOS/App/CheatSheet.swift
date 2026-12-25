import SwiftUI

struct CheatSheet: View {
  let game: Game
  @Environment(\.dismiss) private var dismiss
  @State private var book: CheatBook?
  @State private var failure: String?

  var body: some View {
    Group {
      if let book {
        CheatEditor(title: game.name, original: book)
      } else if let failure {
        VStack {
          ContentUnavailableView(
            "Cheats Unavailable", systemImage: "exclamationmark.triangle",
            description: Text(failure))
          Button("Close") { dismiss() }.keyboardShortcut(.defaultAction)
        }.padding()
      } else {
        ProgressView("Reading cartridge…")
      }
    }
    .frame(
      minWidth: 360, idealWidth: 590, maxWidth: .infinity, minHeight: 270, idealHeight: 550,
      maxHeight: .infinity
    )
    .background(WindowMonitor())
    .task(id: game.url) {
      let url = game.url
      do {
        let result = try await Task.detached(priority: .userInitiated) {
          guard let identifier = CartridgeHeader.cheatID(for: url) else {
            throw CheatIssue.cartridge
          }
          return try CheatBook(identifier: identifier)
        }.value
        if !Task.isCancelled { book = result }
      } catch { failure = error.localizedDescription }
    }
  }
}

struct CheatEditor: View {
  let title: String
  let original: CheatBook.Profile
  @State private var book: CheatBook
  @State private var search = ""
  @State private var onlyEnabled = false
  @State private var editing: CheatEntry?
  @State private var deleting: CheatEntry?
  @State private var error: String?
  @Environment(\.dismiss) private var dismiss

  init(title: String, original: CheatBook) {
    self.title = title
    self.original = original.profile
    _book = State(initialValue: original)
  }

  private var matches: [CheatEntry] {
    let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
    return book.entries.filter { entry in
      (!onlyEnabled || book.enabled(entry))
        && (query.isEmpty || entry.label.localizedStandardContains(query)
          || entry.note.localizedStandardContains(query)
          || entry.options?.keys.contains(where: { $0.localizedStandardContains(query) }) == true)
    }
  }

  var body: some View {
    VStack(spacing: 0) {
      VStack(alignment: .leading, spacing: 14) {
        HStack(spacing: 12) {
          Image(systemName: "wand.and.stars").font(.title2).foregroundStyle(.tint)
            .frame(width: 38, height: 38).background(
              .tint.opacity(0.1), in: .rect(cornerRadius: 10))
          VStack(alignment: .leading, spacing: 2) {
            Text("Cheats").font(.title2.bold())
            Text(title).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(title)
          }
          Spacer(minLength: 0)
          Button("Add Cheat", systemImage: "plus") {
            editing = CheatEntry(note: "", data: [], options: nil)
          }.labelStyle(.iconOnly).help("Add a custom GameShark cheat")
        }
        HStack(spacing: 10) {
          HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("Search cheats", text: $search).textFieldStyle(.plain)
            if !search.isEmpty {
              Button("Clear Search", systemImage: "xmark.circle.fill") { search = "" }
                .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(.secondary)
            }
          }.padding(.horizontal, 9).padding(.vertical, 6).background(
            .quaternary.opacity(0.55), in: .rect(cornerRadius: 8))
          Toggle("Enabled (\(book.count))", isOn: $onlyEnabled).toggleStyle(.button)
            .help("Show enabled cheats only").fixedSize()
        }
      }.padding()
      Divider()
      let results = matches
      if results.isEmpty {
        if book.entries.isEmpty {
          ContentUnavailableView(
            "No Matching Cheats", systemImage: "gamecontroller",
            description: Text(
              "No bundled codes for this cartridge version. Use + to add your own GameShark codes.")
          )
        } else if onlyEnabled && book.count == 0 {
          ContentUnavailableView(
            "No Enabled Cheats", systemImage: "switch.2",
            description: Text("Turn off the Enabled filter to see all cheats."))
        } else {
          ContentUnavailableView.search(text: search)
        }
      } else {
        let groups = Dictionary(grouping: results, by: \.category)
        let categories = results.map(\.category).reduce(into: [String]()) {
          if $0.last != $1 { $0.append($1) }
        }
        List {
          ForEach(categories, id: \.self) { category in
            Section(category.isEmpty ? "General" : category) {
              ForEach(groups[category] ?? []) { entry in row(entry) }
            }
          }
        }.listStyle(.inset).scrollContentBackground(.hidden)
      }
      Divider()
      VStack(alignment: .leading, spacing: 10) {
        Text("Cheats can change saved progress. Keep a separate save slot before using them.")
          .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        HStack {
          Button("Disable All") { book.disableAll() }.disabled(book.count == 0)
          Spacer()
          Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
          Button("Save") {
            do {
              try book.save()
              dismiss()
            } catch { self.error = error.localizedDescription }
          }.keyboardShortcut(.defaultAction).disabled(book.profile == original)
        }
      }.padding()
    }
    .sheet(item: $editing) { entry in
      CustomCheatForm(entry: entry) { name, text in
        try book.saveCustom(name: name, text: text, replacing: entry.custom ? entry : nil)
        search = ""
        onlyEnabled = false
      }
    }
    .alert(
      "Delete Custom Cheat?",
      isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
      presenting: deleting
    ) { entry in
      Button("Delete", role: .destructive) { book.remove(entry) }
      Button("Cancel", role: .cancel) {}
    } message: { entry in
      Text(entry.title)
    }
    .alert(
      "Couldn’t Save Cheats",
      isPresented: Binding(get: { error != nil }, set: { if !$0 { error = nil } })
    ) {
      Button("OK") {}
    } message: {
      Text(error ?? "")
    }
  }

  private func row(_ entry: CheatEntry) -> some View {
    VStack(alignment: .leading, spacing: 5) {
      HStack(spacing: 10) {
        if entry.options == nil {
          Toggle(isOn: Binding(get: { book.enabled(entry) }, set: { book.select(entry, on: $0) })) {
            Text(entry.title).fixedSize(horizontal: false, vertical: true)
          }.toggleStyle(.checkbox)
        } else {
          Text(entry.title).fixedSize(horizontal: false, vertical: true)
        }
        Spacer(minLength: 0)
        if entry.custom {
          Menu("Edit Cheat", systemImage: "ellipsis.circle") {
            Button("Edit…") { editing = entry }
            Button("Delete…", role: .destructive) { deleting = entry }
          }.labelStyle(.iconOnly).menuStyle(.borderlessButton).fixedSize().help(
            "Edit or delete this cheat")
        }
      }
      if entry.options != nil {
        Picker(
          entry.title,
          selection: Binding<String?>(
            get: { book.option(entry) },
            set: { choice in
              book.select(entry, on: choice != nil, option: choice)
            })
        ) {
          Text("Off").tag(String?.none)
          Divider()
          ForEach(entry.choices, id: \.self) { option in Text(option).tag(Optional(option)) }
        }.labelsHidden().pickerStyle(.menu).frame(maxWidth: .infinity, alignment: .leading)
      }
      if !entry.instructions.isEmpty {
        Text(entry.instructions).font(.callout).foregroundStyle(.secondary)
          .fixedSize(horizontal: false, vertical: true)
      }
    }.padding(.vertical, 5)
  }
}

private struct CustomCheatForm: View {
  let entry: CheatEntry
  let save: (String, String) throws -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var name = ""
  @State private var text = ""
  @State private var failure: String?

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text(entry.custom ? "Edit Cheat" : "New Cheat").font(.title2.bold())
      TextField("Cheat name", text: $name)
      Text("GameShark codes").font(.headline)
      TextEditor(text: $text).font(.system(.body, design: .monospaced))
        .frame(minHeight: 70, idealHeight: 125)
        .overlay { RoundedRectangle(cornerRadius: 5).strokeBorder(.quaternary) }
      Text(
        "One line per code, in XXXXXXXX YYYY format. Supports 80/81, A0/A1, 88/89, D0–D3 and 50. New cheats start off."
      )
      .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
      if let failure {
        Text(failure).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
      }
      HStack {
        Spacer()
        Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
        Button(entry.custom ? "Done" : "Add") {
          do {
            try save(name, text)
            dismiss()
          } catch { failure = error.localizedDescription }
        }.keyboardShortcut(.defaultAction)
      }
    }.padding().frame(minWidth: 340, idealWidth: 420)
      .onAppear {
        if entry.custom {
          name = entry.title
          text = entry.data.joined(separator: "\n")
        }
      }
  }
}
