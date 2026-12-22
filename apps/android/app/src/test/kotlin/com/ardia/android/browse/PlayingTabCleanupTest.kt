package com.ardia.android.browse

import android.app.Application
import android.net.Uri
import android.webkit.PermissionRequest
import android.webkit.WebView
import com.ardia.android.core.CoreStore
import com.ardia.android.core.ExpoDatabase
import com.ardia.android.core.ExpoUpgradeReport
import com.ardia.browser.DevelopmentWebViewEngine
import com.ardia.browser.DiscardablePage
import com.ardia.browser.Page
import com.ardia.browser.PageMediaPublisher
import com.ardia.browser.PageRequest
import com.ardia.browser.PageSetup
import com.ardia.mobile.Core
import com.ardia.mobile.CoreConfig
import com.ardia.mobile.OpenRequest
import com.ardia.mobile.SettingKey
import com.ardia.mobile.TabAction
import com.ardia.mobile.TabOrigin
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [32])
class PlayingTabCleanupTest {
    @get:Rule
    val folder = TemporaryFolder()

    @Test
    fun archiveKeepsLoadedPlaybackPipAndGrantsUntilTheyStop() = withBrowser { browser ->
        val engine = browser.engine
        val playing = browser.open("playing")
        val pip = browser.open("pip")
        val camera = browser.open("camera")
        val microphone = browser.open("microphone")
        val paused = browser.open("paused")
        val unloaded = browser.open("unloaded")
        val selected = browser.open("selected")
        for (id in listOf(playing, pip, camera, microphone, paused, unloaded)) engine.open(id, PageSetup())
        browser.report(playing, "playing")
        browser.report(pip, "paused", pip = true)
        browser.report(paused, "paused")
        (engine.existing(unloaded) as DiscardablePage).discard()
        browser.report(unloaded, "playing")

        val cameraPage = checkNotNull(engine.existing(camera))
        cameraPage.grant(PermissionRequest.RESOURCE_VIDEO_CAPTURE, prompt = true)
        val cameraView = cameraPage.view.value as WebView
        cameraView.webViewClient.onPageStarted(cameraView, "https://example.com/next", null)
        assertEquals(setOf(playing, pip), browser.inUseTabIds().toSet())
        cameraPage.grant(PermissionRequest.RESOURCE_VIDEO_CAPTURE, prompt = false)
        val microphonePage = checkNotNull(engine.existing(microphone))
        microphonePage.grant(PermissionRequest.RESOURCE_AUDIO_CAPTURE, prompt = true)

        assertEquals(setOf(playing, pip, camera, microphone), browser.inUseTabIds().toSet())
        browser.store.setText(SettingKey.AUTO_ARCHIVE_INTERVAL, "oneHour")
        browser.archiveInactiveTabs().join()
        assertEquals(setOf(playing, pip, camera, microphone, selected), browser.openIds())

        browser.report(playing, "paused")
        browser.report(pip, "paused")
        cameraView.webViewClient.onPageStarted(cameraView, "https://example.com/another", null)
        (microphonePage as DiscardablePage).discard()
        engine.open(microphone, PageSetup())
        browser.archiveInactiveTabs().join()
        assertEquals(setOf(selected), browser.openIds())
    }

    @Test
    fun closeDuplicatesKeepsPlayingCopyAndOnlyDropsClosedPages() = withBrowser { browser ->
        val playing = browser.open("media")
        val selected = browser.open("media")
        browser.engine.open(playing, PageSetup())
        browser.report(playing, "playing")

        assertTrue(browser.duplicateTabIds().isEmpty())
        assertTrue(browser.closeDuplicateTabs().isEmpty())
        assertEquals(setOf(playing, selected), browser.openIds())
        assertNotNull(browser.engine.existing(playing))

        val active = browser.open("other")
        browser.engine.open(selected, PageSetup())
        assertEquals(listOf(selected), browser.duplicateTabIds())
        assertEquals(listOf(selected), browser.closeDuplicateTabs())
        assertEquals(setOf(playing, active), browser.openIds())
        assertEquals(null, browser.engine.existing(selected))
    }

    private fun Browser.open(path: String): String = checkNotNull(store.tabs.apply(
        TabAction.Open(OpenRequest("https://example.com/$path", null, TabOrigin.TYPED, false, null, true, null, null, null)),
        1,
    ).opened).id

    private fun Browser.openIds(): Set<String> = store.tabs.snapshot().open.map { it.id }.toSet()

    private fun Browser.report(id: String, state: String, pip: Boolean = false) {
        val payload = mapOf("name" to PageMediaPublisher.EVENT, "pageId" to id, "state" to state, "inPictureInPicture" to pip)
        nowPlaying.take(payload)
    }

    private fun Page.grant(resource: String, prompt: Boolean) {
        val web = view.value as WebView
        var granted = false
        val permission = object : PermissionRequest() {
            override fun getOrigin(): Uri = Uri.parse("https://example.com")
            override fun getResources(): Array<String> = arrayOf(resource)
            override fun grant(resources: Array<out String>) { granted = resources.toList() == listOf(resource) }
            override fun deny() = Unit
        }
        checkNotNull(web.webChromeClient).onPermissionRequest(permission)
        if (prompt) checkNotNull(request.value).answer(PageRequest.Answer.Accepted)
        assertTrue(granted)
    }

    private fun withBrowser(test: suspend (Browser) -> Unit) = runBlocking {
        val context = RuntimeEnvironment.getApplication()
        val core = Core.open(CoreConfig(folder.newFolder("core").path, folder.newFolder("group").path, null, 2u, true))
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val engine = DevelopmentWebViewEngine(context)
        try {
            val store = CoreStore(core, scope, ExpoUpgradeReport(ExpoDatabase.NoExpoData, 0, 0))
            val downloads = DownloadCenter(context, store, { engine }, scope)
            test(Browser(context, store, engine, downloads, TabPictures(context), scope))
        } finally {
            engine.livePageIds.forEach(engine::close)
            scope.cancel()
            core.close()
        }
    }
}
