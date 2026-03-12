package com.plato.boox

import android.app.Activity
import android.os.Handler
import android.os.HandlerThread
import android.os.Message
import android.util.Log
import android.view.View
import java.lang.reflect.Method
import java.util.concurrent.atomic.AtomicInteger

/**
 * Bridge between Plato's Rust core and Boox e-ink controller.
 *
 * Uses a single dedicated HandlerThread for all EPD refresh calls,
 * avoiding the overhead of spawning a new thread per update.
 *
 * Uses reflection on hidden framework methods injected into android.view.View
 * by the Boox firmware (same approach as KOReader).
 */
class EpdBridge {

    companion object {
        private const val TAG = "PlatoEpd"

        // Combined waveform+update mode bitmasks
        // Bits 0-3: waveform (DU=1, GC16=2, GC4=3, ANIM=4, REAGL=6)
        // Bit 5: FULL update (32)
        // Bit 6: WAIT for completion (64)
        const val MODE_DU_PARTIAL    = 1            // PARTIAL + DU — fast mono
        const val MODE_GC16_PARTIAL  = 2            // PARTIAL + GC16 — 16-level grayscale
        const val MODE_REAGL_PARTIAL = 6            // PARTIAL + REAGL — text reading, reduced ghosting
        const val MODE_GC16_FULL     = 32 + 64 + 2  // FULL + WAIT + GC16 — clear ghosting flash

        // Full GC refresh interval: flash every N partial updates to clear ghosting
        const val GC_INTERVAL = 32

        // Minimum region area (pixels) to count toward GC interval.
        const val MIN_GC_REGION = 200

        // Burst detection: if BURST_WINDOW_SIZE updates arrive within BURST_WINDOW_MS,
        // we're in a burst (sync, fast scroll) — suppress auto-GC to avoid flickering.
        const val BURST_WINDOW_SIZE = 6
        const val BURST_WINDOW_MS = 800L

        private const val MSG_REFRESH = 1
    }

    private var activity: Activity? = null

    // Framework reflection methods (injected by Boox firmware into android.view.View)
    private var setDefaultUpdateMode: Method? = null
    private var resetUpdateMode: Method? = null
    private var refreshScreen5: Method? = null
    private var refreshScreen1: Method? = null

    // Counter for automatic GC interval
    private val partialCount = AtomicInteger(0)

    // Single refresh thread + handler
    private var refreshThread: HandlerThread? = null
    private var refreshHandler: Handler? = null

    // Debounce tiny refreshes
    @Volatile private var lastPartialTime = 0L

    // Burst detection: suppress auto-GC during rapid UI updates (sync, list scroll)
    private val burstTimestamps = LongArray(BURST_WINDOW_SIZE)
    private var burstIndex = 0
    @Volatile private var inBurst = false

    private var initialized = false

    private fun bypassHiddenApi() {
        try {
            val forName = Class::class.java.getDeclaredMethod("forName", String::class.java)
            val getDeclaredMethod = Class::class.java.getDeclaredMethod(
                "getDeclaredMethod", String::class.java, arrayOf<Class<*>>()::class.java
            )
            val vmRuntime = forName.invoke(null, "dalvik.system.VMRuntime") as Class<*>
            val getRuntime = getDeclaredMethod.invoke(vmRuntime, "getRuntime", null) as Method
            val setHiddenApiExemptions = getDeclaredMethod.invoke(
                vmRuntime, "setHiddenApiExemptions", arrayOf(Array<String>::class.java)
            ) as Method
            val runtime = getRuntime.invoke(null)
            setHiddenApiExemptions.invoke(runtime, arrayOf("L"))
            Log.i(TAG, "Hidden API bypass applied")
        } catch (e: Exception) {
            Log.w(TAG, "Hidden API bypass failed: ${e.message}")
        }
    }

    fun init(activity: Activity) {
        if (initialized) return
        initialized = true
        this.activity = activity

        try {
            bypassHiddenApi()

            val viewClass = Class.forName("android.view.View")

            setDefaultUpdateMode = findViewMethod(viewClass, "setDefaultUpdateMode", Integer.TYPE)
            resetUpdateMode = findViewMethod(viewClass, "resetUpdateMode")
            refreshScreen5 = findViewMethod(viewClass, "refreshScreen",
                Integer.TYPE, Integer.TYPE, Integer.TYPE, Integer.TYPE, Integer.TYPE)
            refreshScreen1 = findViewMethod(viewClass, "refreshScreen", Integer.TYPE)

            Log.i(TAG, "Framework EPD: setDefaultUpdateMode=${setDefaultUpdateMode != null} " +
                "resetUpdateMode=${resetUpdateMode != null} " +
                "refreshScreen5=${refreshScreen5 != null} " +
                "refreshScreen1=${refreshScreen1 != null}")

            // Suppress system EPD controller globally — we manage all refreshes ourselves.
            // Mode 5 = "None" — tells the system not to do automatic refreshes.
            val decorView = activity.window.decorView
            try {
                setDefaultUpdateMode?.invoke(decorView, 5)
                Log.i(TAG, "System EPD suppressed globally")
            } catch (e: Exception) {
                Log.w(TAG, "Failed to suppress system EPD: ${e.message}")
            }

        } catch (e: Exception) {
            Log.e(TAG, "Failed to init framework EPD: ${e.message}", e)
        }

        // Start the single refresh thread
        refreshThread = HandlerThread("PlatoEpdRefresh").also { it.start() }
        refreshHandler = object : Handler(refreshThread!!.looper) {
            override fun handleMessage(msg: Message) {
                val data = msg.obj as? RefreshRequest ?: return
                doRefresh(data)
            }
        }
    }

    fun destroy() {
        refreshThread?.quitSafely()
        refreshThread = null
        refreshHandler = null
    }

    private fun findViewMethod(cls: Class<*>, name: String, vararg params: Class<*>): Method? {
        return try {
            cls.getMethod(name, *params).also { it.isAccessible = true }
        } catch (_: NoSuchMethodException) {
            try {
                cls.getDeclaredMethod(name, *params).also { it.isAccessible = true }
            } catch (_: NoSuchMethodException) {
                null
            }
        }
    }

    /** Data class for a queued refresh request. */
    private data class RefreshRequest(
        val targetView: View,
        val x: Int, val y: Int, val width: Int, val height: Int,
        val mode: Int,
        val delayMs: Long
    )

    /**
     * Execute a refresh on the handler thread.
     */
    private fun doRefresh(req: RefreshRequest) {
        try {
            if (refreshScreen5 != null) {
                refreshScreen5!!.invoke(req.targetView, req.x, req.y, req.width, req.height, req.mode)
            } else if (refreshScreen1 != null) {
                refreshScreen1!!.invoke(req.targetView, req.mode)
            }

            // Sleep AFTER the refresh to let the e-ink panel settle before next update
            if (req.delayMs > 0) {
                Thread.sleep(req.delayMs)
            }
        } catch (e: Exception) {
            Log.e(TAG, "EPD update error: ${e.message}")
        }
    }

    /**
     * Called from Rust via JNI through MainActivity.requestEinkUpdate().
     */
    fun requestUpdate(
        view: View,
        x: Int, y: Int, width: Int, height: Int,
        waveformMode: Int,
        fullRefresh: Boolean
    ) {
        val act = activity ?: return
        val handler = refreshHandler ?: return
        val targetView = act.window.decorView

        val regionArea = width.toLong() * height.toLong()

        // Determine mode and delay
        val mode: Int
        val delayMs: Long

        if (fullRefresh) {
            mode = MODE_GC16_FULL
            delayMs = 50
            partialCount.set(0)
        } else {
            // Only count substantial regions toward GC interval
            val count = if (regionArea >= MIN_GC_REGION) {
                partialCount.incrementAndGet()
            } else {
                partialCount.get()
            }

            if (count >= GC_INTERVAL && regionArea >= MIN_GC_REGION && !inBurst) {
                mode = MODE_GC16_FULL
                delayMs = 50
                partialCount.set(0)
            } else {
                when (waveformMode) {
                    1 -> {
                        // DU: fast partial, 1-bit
                        mode = MODE_DU_PARTIAL
                        delayMs = 0
                    }
                    6 -> {
                        // REAGL: multi-frame waveform, needs panel settle time
                        mode = MODE_REAGL_PARTIAL
                        delayMs = 120
                    }
                    2 -> {
                        // GC16: 16-level grayscale for UI elements
                        mode = MODE_GC16_PARTIAL
                        delayMs = 0
                    }
                    else -> {
                        mode = MODE_REAGL_PARTIAL
                        delayMs = 120
                    }
                }
            }
        }

        // Track update rate for burst detection
        val now = System.currentTimeMillis()

        // Debounce rapid tiny refreshes (cursor blinks etc.)
        if (!fullRefresh && regionArea < MIN_GC_REGION) {
            if (now - lastPartialTime < 16) {
                return
            }
        }
        lastPartialTime = now

        // Burst detection: track recent update timestamps
        burstTimestamps[burstIndex % BURST_WINDOW_SIZE] = now
        burstIndex++
        if (burstIndex >= BURST_WINDOW_SIZE) {
            val oldest = burstTimestamps[(burstIndex) % BURST_WINDOW_SIZE]
            inBurst = (now - oldest) < BURST_WINDOW_MS
        }

        // Queue the refresh — every refresh is executed, no coalescing/dropping
        val request = RefreshRequest(targetView, x, y, width, height, mode, delayMs)
        val msg = Message.obtain(handler, MSG_REFRESH, request)
        handler.sendMessage(msg)
    }
}
