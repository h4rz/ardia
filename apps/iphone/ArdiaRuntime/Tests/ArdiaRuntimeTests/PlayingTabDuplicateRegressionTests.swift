import ArdiaDeck
import ArdiaRuntime
import ArdiaShell
@testable import ArdiaWeb
import Testing

struct PlayingTabDuplicateRegressionTests {
  @Test func playingCopyStaysOpenBesideSelectedCopy() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    let web = WebSession(
      snapshots: TabSnapshotStore(directory: nil), downloads: DownloadCenter(directory: nil), sessions: SessionStateStore(directory: nil))
    let source = LiveDeckSource(runtime: runtime, model: model, web: web)
    let url = "https://example.com/media"
    try runtime.apply(.open(url: url, isPrivate: false, fromAnotherApp: false), nowMs: 1)
    let first = try #require(runtime.tabsSnapshot().tabs.first)
    let playing = web.show(first)
    try runtime.apply(.open(url: url, isPrivate: false, fromAnotherApp: false), nowMs: 2)
    let second = try #require(runtime.tabsSnapshot().tabs.first { $0.id != first.id })
    web.show(second)

    let deck = DeckModel(source: source, app: model)
    #expect(deck.duplicateCount == 1)
    playing.state.media = MediaReport(state: .playing, title: "", artist: "", duration: nil, position: 0, rate: 1, isVideo: true)
    web.mediaChanged(playing)

    #expect(deck.duplicateCount == 0)
    #expect(source.closeDuplicates().isEmpty)
    #expect(Set(runtime.tabsSnapshot().tabs.map(\.id)) == [first.id, second.id])

    playing.resetMedia()
    #expect(deck.duplicateCount == 1)
    web.closeAllPages()
    await runtime.close()
  }
}
