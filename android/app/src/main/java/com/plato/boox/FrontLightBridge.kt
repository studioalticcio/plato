package com.plato.boox

import android.app.Activity
import android.content.Context
import android.util.Log
import java.lang.reflect.Method

/**
 * Bridge to Boox's native frontlight via android.onyx.hardware.DeviceController.
 *
 * Calls the system framework class directly, bypassing the Onyx SDK's
 * FrontLightController which has issues with Device initialization in
 * third-party app context.
 *
 * NOTE: Requires hidden API bypass on Android 12+:
 *   adb shell settings put global hidden_api_policy 1
 * Or use meta-reflection at app startup (see HiddenApiBypasser).
 *
 * This device (Note Air 3 BW) has CTM (Cold+Warm) frontlight:
 *   hasFLBrightness=false, hasCTMBrightness=true
 * So we use setColdLightDeviceValue/setWarmLightDeviceValue.
 */
class FrontLightBridge(activity: Activity) {

    companion object {
        private const val TAG = "PlatoFrontLight"
        private const val DC_CLASS = "android.onyx.hardware.DeviceController"
        private const val LIGHT_TYPE_WARM = 2
        private const val LIGHT_TYPE_COLD = 3
    }

    private val activityRef = activity
    private var initialized = false

    // Methods (all static on DeviceController)
    private var setColdLight: Method? = null          // setColdLightDeviceValue(Context, int) -> void
    private var setWarmLight: Method? = null           // setWarmLightDeviceValue(Context, int) -> void  (may not exist)
    private var setLightValue2: Method? = null         // setLightValue(int type, int value) -> void
    private var openFrontLightType: Method? = null     // openFrontLight(int) -> boolean
    private var openFrontLightCtx: Method? = null      // openFrontLight(Context) -> boolean
    private var getLightValue: Method? = null           // getLightValue(int) -> int
    private var getMaxLightValue: Method? = null        // getMaxLightValue(int) -> int

    private var coldMax = 255
    private var warmMax = 255

    init {
        try {
            // Bypass hidden API restrictions (Android 12+)
            bypassHiddenApi()

            val dcClass = Class.forName(DC_CLASS)
            Log.i(TAG, "Loaded $DC_CLASS")

            val intType = Int::class.javaPrimitiveType!!
            val ctxType = Context::class.java

            // Find methods using getDeclaredMethod (hidden API, made accessible)
            setColdLight = find(dcClass, "setColdLightDeviceValue", ctxType, intType)
            setWarmLight = find(dcClass, "setWarmLightDeviceValue", ctxType, intType)
            setLightValue2 = find(dcClass, "setLightValue", intType, intType)
            openFrontLightType = find(dcClass, "openFrontLight", intType)
            openFrontLightCtx = find(dcClass, "openFrontLight", ctxType)
            getLightValue = find(dcClass, "getLightValue", intType)
            getMaxLightValue = find(dcClass, "getMaxLightValue", intType)

            Log.i(TAG, "setCold=${setColdLight != null} setWarm=${setWarmLight != null} " +
                "setLV2=${setLightValue2 != null} openType=${openFrontLightType != null} " +
                "getLV=${getLightValue != null} getMax=${getMaxLightValue != null}")

            // Get hardware max
            try {
                val mc = getMaxLightValue?.invoke(null, LIGHT_TYPE_COLD)
                val mw = getMaxLightValue?.invoke(null, LIGHT_TYPE_WARM)
                if (mc is Int && mc > 0) coldMax = mc
                if (mw is Int && mw > 0) warmMax = mw
                Log.i(TAG, "Max: cold=$coldMax warm=$warmMax")
            } catch (e: Exception) {
                Log.d(TAG, "Can't get max: ${e.message}")
            }

            // Read current
            try {
                val cc = getLightValue?.invoke(null, LIGHT_TYPE_COLD)
                val cw = getLightValue?.invoke(null, LIGHT_TYPE_WARM)
                Log.i(TAG, "Current: cold=$cc/$coldMax warm=$cw/$warmMax")
            } catch (e: Exception) {
                Log.d(TAG, "Can't read current: ${e.message}")
            }

            initialized = true

        } catch (e: ClassNotFoundException) {
            Log.e(TAG, "$DC_CLASS not found", e)
        } catch (e: Exception) {
            Log.e(TAG, "Init failed: ${e.message}", e)
        }
    }

    private fun find(cls: Class<*>, name: String, vararg params: Class<*>): Method? {
        return try {
            cls.getDeclaredMethod(name, *params).also { it.isAccessible = true }
        } catch (_: NoSuchMethodException) {
            try {
                cls.getMethod(name, *params)
            } catch (_: NoSuchMethodException) {
                null
            }
        }
    }

    /**
     * Bypass Android 12+ hidden API restrictions using meta-reflection.
     * Uses getDeclaredMethod on Class.class to get forName/getDeclaredMethod
     * without triggering the hidden API check, then uses those to access
     * the restricted methods.
     */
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

    fun setBrightness(percent: Int) {
        if (!initialized) return
        val hw = (percent.coerceIn(0, 100) * coldMax / 100)
        activityRef.runOnUiThread {
            try {
                if (hw > 0) {
                    openFrontLightType?.invoke(null, LIGHT_TYPE_COLD)
                }
                // Try setColdLightDeviceValue first, then setLightValue(type, value)
                if (setColdLight != null) {
                    setColdLight!!.invoke(null, activityRef, hw)
                } else if (setLightValue2 != null) {
                    setLightValue2!!.invoke(null, LIGHT_TYPE_COLD, hw)
                }
                Log.d(TAG, "Brightness: $percent% (hw=$hw/$coldMax)")
            } catch (e: Exception) {
                Log.w(TAG, "setBrightness failed: ${e.message}", e)
            }
        }
    }

    fun setWarmth(percent: Int) {
        if (!initialized) return
        val hw = (percent.coerceIn(0, 100) * warmMax / 100)
        activityRef.runOnUiThread {
            try {
                if (hw > 0) {
                    openFrontLightType?.invoke(null, LIGHT_TYPE_WARM)
                }
                if (setWarmLight != null) {
                    setWarmLight!!.invoke(null, activityRef, hw)
                } else if (setLightValue2 != null) {
                    setLightValue2!!.invoke(null, LIGHT_TYPE_WARM, hw)
                }
                Log.d(TAG, "Warmth: $percent% (hw=$hw/$warmMax)")
            } catch (e: Exception) {
                Log.w(TAG, "setWarmth failed: ${e.message}", e)
            }
        }
    }

    /**
     * Read current cold light brightness as 0-100 percentage.
     */
    fun getBrightness(): Int {
        if (!initialized) return -1
        return try {
            val raw = getLightValue?.invoke(null, LIGHT_TYPE_COLD) as? Int ?: return -1
            if (coldMax > 0) (raw * 100 / coldMax).coerceIn(0, 100) else -1
        } catch (e: Exception) {
            Log.d(TAG, "getBrightness failed: ${e.message}")
            -1
        }
    }

    /**
     * Read current warm light value as 0-100 percentage.
     */
    fun getWarmth(): Int {
        if (!initialized) return -1
        return try {
            val raw = getLightValue?.invoke(null, LIGHT_TYPE_WARM) as? Int ?: return -1
            if (warmMax > 0) (raw * 100 / warmMax).coerceIn(0, 100) else -1
        } catch (e: Exception) {
            Log.d(TAG, "getWarmth failed: ${e.message}")
            -1
        }
    }
}
