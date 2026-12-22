package com.ardia.browser

interface DiscardablePage {
    val isLive: Boolean

    fun makeLive()

    fun discard()
}

class LivePageRoster<P : DiscardablePage>(limit: Int, private val kept: () -> PageMediaKeeper.Kept = { PageMediaKeeper.Kept.NONE }) {
    val limit: Int = maxOf(1, limit)
    private val recency = ArrayList<String>()
    private val pages = LinkedHashMap<String, P>()
    private var shown = emptySet<String>()

    val liveIds: List<String> get() = recency.filter { pages[it]?.isLive == true }

    val mostRecent: String? get() = recency.lastOrNull()

    val allPages: Collection<P> get() = pages.values

    fun page(id: String): P? = pages[id]

    fun register(page: P, id: String) {
        pages[id] = page
    }

    fun show(id: String?, peekSourceId: String?) {
        shown = setOfNotNull(id, peekSourceId)
        retrim()
    }

    fun activate(id: String) {
        val page = pages[id] ?: return
        recency.remove(id)
        recency.add(id)
        if (!page.isLive) page.makeLive()
        trim(protectedPages())
    }

    fun prime(id: String) {
        val page = pages[id] ?: return
        if (page.isLive) return
        val protected = protectedPages()
        if (liveIds.count { it in protected } >= limit) return
        if (id !in recency) recency.add((recency.size - 1).coerceAtLeast(0), id)
        page.makeLive()
        trim(protected + id)
    }

    fun remove(id: String): P? {
        recency.remove(id)
        shown -= id
        val page = pages.remove(id) ?: return null
        if (page.isLive) page.discard()
        return page
    }

    fun retrim() {
        trim(protectedPages())
    }

    fun discardAll(except: String?) {
        val firm = kept().underPressure
        for (id in recency) {
            if (id == except || id in firm) continue
            val page = pages[id] ?: continue
            if (page.isLive) page.discard()
        }
        recency.retainAll { it != except && it in firm && pages[it]?.isLive == true }
        if (except != null && pages[except]?.isLive == true) recency.add(except)
    }

    private fun protectedPages(): Set<String> =
        kept().let { it.firm + it.whileMemoryAllows } + shown + listOfNotNull(mostRecent)

    private fun trim(protected: Set<String>) {
        val live = liveIds.toMutableList()
        while (live.size > limit) {
            val oldest = live.firstOrNull { it !in protected } ?: break
            pages[oldest]?.discard()
            recency.remove(oldest)
            live.remove(oldest)
        }
    }
}
