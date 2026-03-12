package com.plato.boox

import android.app.NativeActivity
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Bundle
import android.util.Log
import android.view.View

/**
 * Thin Android launcher for Plato on Boox devices.
 *
 * This NativeActivity hosts the Rust binary (libplato_boox.so),
 * which renders directly to the ANativeWindow surface.
 *
 * The e-ink refresh is handled by [EpdBridge] via JNI callbacks
 * from the Rust side.
 */
class MainActivity : NativeActivity() {

    companion object {
        private const val TAG = "PlatoBoox"

        init {
            System.loadLibrary("plato_boox")
        }
    }

    private val epdBridge = EpdBridge()
    private var frontLightBridge: FrontLightBridge? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Log.i(TAG, "Plato Boox launcher starting")

        // Initialize EPD bridge with context to load Onyx SDK
        epdBridge.init(this)

        // Initialize front light bridge (uses same Onyx SDK)
        frontLightBridge = FrontLightBridge(this)

        // Keep the screen on while Plato is active
        window.decorView.keepScreenOn = true

        // Go fullscreen / immersive
        window.decorView.systemUiVisibility = (
            View.SYSTEM_UI_FLAG_FULLSCREEN
            or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
            or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
            or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
            or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
        )

        Log.i(TAG, "Display: ${window.decorView.width}x${window.decorView.height}")
    }

    override fun onResume() {
        super.onResume()
        // Re-apply immersive mode
        window.decorView.systemUiVisibility = (
            View.SYSTEM_UI_FLAG_FULLSCREEN
            or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
            or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
            or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
            or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
        )
    }

    /**
     * Called from Rust via JNI to request an e-ink screen refresh.
     */
    @Suppress("unused") // Called from native code
    fun requestEinkUpdate(
        x: Int, y: Int, width: Int, height: Int,
        fullRefresh: Boolean, waveformMode: Int
    ) {
        epdBridge.requestUpdate(
            window.decorView, x, y, width, height,
            waveformMode, fullRefresh
        )
    }

    /**
     * Set frontlight brightness (0-100 percentage).
     * Uses Onyx SDK FrontLightController for e-ink frontlight control.
     */
    @Suppress("unused") // Called from native code
    fun setFrontlightBrightness(percent: Int) {
        frontLightBridge?.setBrightness(percent) ?: run {
            Log.w(TAG, "FrontLightBridge not initialized, falling back to window brightness")
            runOnUiThread {
                val attrs = window.attributes
                attrs.screenBrightness = percent.coerceIn(0, 100) / 100.0f
                window.attributes = attrs
            }
        }
    }

    /**
     * Set frontlight warmth/color temperature (0-100 percentage).
     * Uses Onyx SDK FrontLightController for warmth control.
     */
    @Suppress("unused") // Called from native code
    fun setFrontlightWarmth(percent: Int) {
        frontLightBridge?.setWarmth(percent) ?: run {
            Log.w(TAG, "FrontLightBridge not initialized, can't set warmth")
        }
    }

    /**
     * Get battery capacity percentage (0-100).
     * Called from Rust via JNI.
     */
    @Suppress("unused") // Called from native code
    fun getBatteryCapacity(): Int {
        val bm = getSystemService(BATTERY_SERVICE) as? BatteryManager
        if (bm != null) {
            val level = bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
            if (level >= 0) return level
        }
        // Fallback: sticky broadcast
        val intent = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        if (intent != null) {
            val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
            val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
            if (level >= 0 && scale > 0) return (level * 100) / scale
        }
        return -1
    }

    /**
     * Get battery charging status.
     * Returns: 0=Unknown, 1=Charging, 2=Discharging, 3=NotCharging, 4=Full
     * Called from Rust via JNI.
     */
    @Suppress("unused") // Called from native code
    fun getBatteryStatus(): Int {
        val intent = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        return intent?.getIntExtra(BatteryManager.EXTRA_STATUS, 0) ?: 0
    }

    /**
     * Get current frontlight brightness (0-100 percentage).
     * Called from Rust via JNI at startup to initialize the slider.
     */
    @Suppress("unused") // Called from native code
    fun getFrontlightBrightness(): Int {
        return frontLightBridge?.getBrightness() ?: -1
    }

    /**
     * Get current frontlight warmth (0-100 percentage).
     * Called from Rust via JNI at startup to initialize the slider.
     */
    @Suppress("unused") // Called from native code
    fun getFrontlightWarmth(): Int {
        return frontLightBridge?.getWarmth() ?: -1
    }

    override fun onDestroy() {
        epdBridge.destroy()
        super.onDestroy()
    }
}
