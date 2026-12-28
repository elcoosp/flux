package dev.flux.app.native

import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.VmError
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH

/**
 * Caps 10 & 11 — DeepLink and Sensors (FLUX-088 slice 40): hand a URL to the
 * system resolver and sample the device's real motion sensors, behind the
 * [NativeCapabilityHost] seam. The dispatch facade lives in
 * `AndroidNativeCapabilityHost.kt`.
 */

/** How long a synchronous sensor sample listens before unregistering (ms). */
private const val SENSOR_SAMPLE_MS: Long = 50

/**
 * DeepLink method dispatch: `openURL` (method 1) hands the URL to the system so
 * it opens the matching app / browser; resolves `false` when nothing can
 * handle it.
 */
internal fun AndroidNativeCapabilityHost.deepLink(
    methodId: UShort,
    args: FluxValue,
    resolve: (FluxValue) -> Unit,
) {
    when (methodId) {
        1u.toUShort() -> {
            // openURL: hand the URL to the system so it opens the matching app /
            // browser. `args` carries the url string (interned) as field 0.
            val url = pathOf(args) ?: throw VmError(TYPE_MISMATCH, 0u)
            val intent = android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url))
            intent.addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
            if (intent.resolveActivity(context.packageManager) != null) {
                context.startActivity(intent)
                resolve(FluxValue.BoolVal(true))
            } else {
                resolve(FluxValue.BoolVal(false))
            }
        }
        else -> throw VmError(TYPE_MISMATCH, 0u)
    }
}

/**
 * Sensors method dispatch: `read` (method 1) samples the device's real motion
 * sensors (accelerometer + gyroscope) and returns their current readings as a
 * record.
 */
internal fun AndroidNativeCapabilityHost.sensors(
    methodId: UShort,
    args: FluxValue,
    resolve: (FluxValue) -> Unit,
) {
    when (methodId) {
        1u.toUShort() -> {
            // read: sample the device's real motion sensors (accelerometer +
            // gyroscope) and return their current readings as a record.
            val manager =
                context.getSystemService(android.content.Context.SENSOR_SERVICE) as? android.hardware.SensorManager
            if (manager == null) {
                resolve(FluxValue.RecordVal(emptyList()))
                return
            }
            val fields = mutableListOf<FluxValue.Field>()
            sampleSensor(manager, android.hardware.Sensor.TYPE_ACCELEROMETER)?.let { (x, y, z) ->
                fields += FluxValue.Field(0u, vectorRecord("accelerometer", x, y, z))
            }
            sampleSensor(manager, android.hardware.Sensor.TYPE_GYROSCOPE)?.let { (x, y, z) ->
                fields += FluxValue.Field(1u, vectorRecord("gyroscope", x, y, z))
            }
            resolve(FluxValue.RecordVal(fields))
        }
        else -> throw VmError(TYPE_MISMATCH, 0u)
    }
}

/**
 * Registers a one-shot listener for [type], waits a brief window
 * ([SENSOR_SAMPLE_MS]), then unregisters to avoid a leak. Returns the last
 * observed reading, or null when the sensor is absent / silent.
 */
private fun sampleSensor(
    manager: android.hardware.SensorManager,
    type: Int,
): Triple<Float, Float, Float>? {
    val sensor = manager.getDefaultSensor(type) ?: return null
    var reading: Triple<Float, Float, Float>? = null
    val listener =
        object : android.hardware.SensorEventListener {
            override fun onSensorChanged(event: android.hardware.SensorEvent) {
                if (event.values.size >= 3) {
                    reading = Triple(event.values[0], event.values[1], event.values[2])
                }
            }

            override fun onAccuracyChanged(
                s: android.hardware.Sensor,
                accuracy: Int,
            ) = Unit
        }
    manager.registerListener(listener, sensor, android.hardware.SensorManager.SENSOR_DELAY_UI)
    // Sample for a brief window, then unregister to avoid a leak.
    try {
        Thread.sleep(SENSOR_SAMPLE_MS)
    } catch (_: InterruptedException) {
        // Interrupted: return whatever we have so far.
    }
    manager.unregisterListener(listener)
    return reading
}

/** Builds the `<name> + (x, y, z)` record the sensor read returns per sensor. */
private fun AndroidNativeCapabilityHost.vectorRecord(
    name: String,
    x: Float,
    y: Float,
    z: Float,
): FluxValue {
    val nameId = resolver.intern(name)
    val fx = resolver.intern(x.toString())
    val fy = resolver.intern(y.toString())
    val fz = resolver.intern(z.toString())
    return FluxValue.RecordVal(
        listOf(
            FluxValue.Field(0u, FluxValue.StrVal(nameId)),
            FluxValue.Field(1u, FluxValue.StrVal(fx)),
            FluxValue.Field(2u, FluxValue.StrVal(fy)),
            FluxValue.Field(3u, FluxValue.StrVal(fz)),
        ),
    )
}
