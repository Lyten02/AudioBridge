package app.audiobridge

/** Reduces the default network's capability updates to the changes that matter for reaching a PC. */
internal class LinkTracker {
    private data class Link(val wifi: Boolean, val metered: Boolean)

    /** [first] = nothing was known before; [joinedWifi] = Wi-Fi (or Ethernet) replaced another or no network. */
    data class Change(val first: Boolean, val joinedWifi: Boolean, val metered: Boolean)

    private var link: Link? = null
    private var known = false

    /** Returns null if nothing relevant changed (signal strength and the like). */
    fun update(wifi: Boolean, metered: Boolean): Change? {
        val now = Link(wifi, metered)
        val before = link
        if (now == before) return null
        link = now
        val first = !known
        known = true
        return Change(first, joinedWifi = wifi && !first && before?.wifi != true, metered = metered)
    }

    fun lost() {
        link = null
        known = true
    }
}
