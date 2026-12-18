import Foundation
import Testing
@testable import ArdiaWeb

@Suite struct PageZoomStyleTests {
  @Test(arguments: [(1.25, "zoom:' + scale"), (1.5, "zoom:' + scale")])
  func `a zoomed page gets the zoom style`(zoom: Double, marker: String) {
    let script = PageZoomStyle.script(host: "example.com", zoom: zoom)
    #expect(script.contains("const scale = \(zoom);"))
    #expect(script.contains(marker))
    #expect(script.contains("__ardia_page_zoom"))
  }

  @Test func `zoom of one removes the style`() {
    let script = PageZoomStyle.script(host: "example.com", zoom: 1)
    #expect(script.contains("const scale = 1;"))
    #expect(script.contains("existing.remove()"))
  }

  @Test func `a different host is ignored by the script`() {
    let script = PageZoomStyle.script(host: "example.com", zoom: 1.5)
    #expect(script.contains(#"location.hostname !== "example.com""#))
  }

  @Test func `hosts are escaped as JSON`() {
    let script = PageZoomStyle.script(host: #"a"b\c"#, zoom: 1.5)
    #expect(script.contains(#"location.hostname !== "a\"b\\c""#))
  }
}
