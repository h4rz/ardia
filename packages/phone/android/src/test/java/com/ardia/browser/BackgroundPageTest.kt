package com.ardia.browser

import android.os.SystemClock
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], shadows = [ShadowWebViewFeature::class])
class BackgroundPageTest {
    @Test
    fun aBackgroundPageWaitsUnloadedWhenOnlyMediaAndShownPagesAreLive() {
        val engine = DevelopmentWebViewEngine(RuntimeEnvironment.getApplication())
        val media = List(4) { "media-$it" }
        try {
            media.forEachIndexed { index, id ->
                engine.open(id, PageSetup())
                engine.holdForMedia(id, playing = index >= 2)
            }
            val source = engine.open("source", PageSetup.fresh("https://source.test/", VisitKind.Link)) as WebViewPage
            engine.show("source")
            val sourceView = source.webViewOrNull
            engine.open("peek", PageSetup.fresh("https://peek.test/", VisitKind.Link))

            val setup = PageSetup.fresh("https://background.test/", VisitKind.Link)
            val background = engine.open("background", setup, primed = true) as WebViewPage

            assertEquals(media + listOf("source", "peek"), engine.livePageIds)
            assertSame(sourceView, source.webViewOrNull)
            assertFalse(background.isLive)

            engine.close("peek")
            engine.show("background")
            engine.open("background", setup)
            assertEquals("https://background.test/", shadowOf(background.webViewOrNull).lastLoadedUrl)
            assertTrue(source.isLive)
        } finally {
            (media + listOf("source", "peek", "background")).forEach(engine::close)
        }
    }

    private fun DevelopmentWebViewEngine.holdForMedia(id: String, playing: Boolean) {
        val now = SystemClock.uptimeMillis()
        val report = PageMediaReport(id, if (playing) PageMediaState.Playing else PageMediaState.Paused, hasVideo = true)
        val frame = PageMediaFrames.Frame(report, id, now, 0.0, now, 0.0, now.takeUnless { playing })
        mediaHeard(id, PageMediaIntake.Heard(publish = true, renewed = false, frame = frame))
    }
}
