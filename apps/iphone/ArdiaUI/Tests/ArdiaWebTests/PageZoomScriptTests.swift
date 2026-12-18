#if canImport(JavaScriptCore)
import Foundation
import JavaScriptCore
import Testing
@testable import ArdiaWeb

@Suite struct PageZoomScriptTests {
  static let harness = """
    function CSSStyleSheet() { this.cssText = ''; this.replaced = 0; }
    CSSStyleSheet.prototype.replaceSync = function (text) { this.cssText = text; this.replaced += 1; };
    function makePage(hostname) {
      var own = new CSSStyleSheet();
      own.cssText = 'body{margin:0}';
      return { document: { adoptedStyleSheets: [own] }, location: { hostname: hostname }, own: own };
    }
    var page = makePage('en.wikipedia.org');
    var document = page.document;
    var location = page.location;
    function zoomRules() { return document.adoptedStyleSheets.map(function (s) { return s.cssText; }).join('|'); }
    """

  func context(host: String = "en.wikipedia.org") throws -> JSContext {
    let context = try #require(JSContext())
    context.evaluateScript(Self.harness)
    context.evaluateScript("page = makePage('\(host)'); document = page.document; location = page.location;")
    return context
  }

  func run(_ context: JSContext, host: String?, scale: Double) {
    context.evaluateScript(PageZoomScript.script(host: host, scale: scale))
  }

  func sheetCount(_ context: JSContext) -> Int { Int(context.evaluateScript("document.adoptedStyleSheets.length").toInt32()) }

  @Test func `a level adds one sheet and keeps the page's own sheets`() throws {
    let context = try context()
    run(context, host: "en.wikipedia.org", scale: 1.5)
    #expect(sheetCount(context) == 2)
    #expect(context.evaluateScript("zoomRules()").toString() == "body{margin:0}|html{zoom:1.5 !important}html,body{min-width:0 !important}")
  }

  @Test func `a changed level rewrites the same sheet and 100 percent empties it`() throws {
    let context = try context()
    run(context, host: "en.wikipedia.org", scale: 1.25)
    run(context, host: "en.wikipedia.org", scale: 1.75)
    #expect(sheetCount(context) == 2)
    #expect(context.evaluateScript("zoomRules()").toString() == "body{margin:0}|html{zoom:1.75 !important}html,body{min-width:0 !important}")
    run(context, host: "en.wikipedia.org", scale: 1)
    #expect(sheetCount(context) == 2)
    #expect(context.evaluateScript("zoomRules()").toString() == "body{margin:0}|")
  }

  @Test func `www and a trailing dot still match the site`() throws {
    let context = try context(host: "WWW.Wikipedia.org.")
    run(context, host: "wikipedia.org", scale: 1.25)
    #expect(sheetCount(context) == 2)
    #expect(PageZoomScript.site("www.Example.com.") == "example.com")
  }

  @Test func `a document on another host is left alone`() throws {
    let context = try context(host: "example.com")
    run(context, host: "en.wikipedia.org", scale: 1.5)
    #expect(sheetCount(context) == 1)
  }

  @Test func `100 percent on a fresh page adds no sheet`() throws {
    let context = try context()
    run(context, host: "en.wikipedia.org", scale: 1)
    #expect(sheetCount(context) == 1)
  }

  @Test func `a missing host never matches`() throws {
    let context = try context(host: "")
    run(context, host: nil, scale: 1.5)
    #expect(sheetCount(context) == 1)
  }

  @Test func `NaN, negative and out of range levels are clamped or dropped`() throws {
    let context = try context()
    run(context, host: "en.wikipedia.org", scale: .nan)
    run(context, host: "en.wikipedia.org", scale: -2)
    #expect(sheetCount(context) == 1)
    run(context, host: "en.wikipedia.org", scale: 40)
    #expect(context.evaluateScript("zoomRules()").toString() == "body{margin:0}|html{zoom:3 !important}html,body{min-width:0 !important}")
    run(context, host: "en.wikipedia.org", scale: 0.01)
    #expect(context.evaluateScript("zoomRules()").toString() == "body{margin:0}|html{zoom:0.5 !important}html,body{min-width:0 !important}")
  }

  @Test func `a hostile host stays a quoted string`() throws {
    let source = PageZoomScript.script(host: "a\"; throw 1; //", scale: 1.5)
    let context = try context()
    context.evaluateScript(source)
    #expect(context.exception == nil)
    #expect(sheetCount(context) == 1)
  }
}
#endif
