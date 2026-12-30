package dev.crow.browser

import android.view.View
import android.view.animation.Animation
import android.view.animation.DecelerateInterpolator
import android.view.animation.Interpolator
import android.view.animation.Transformation

/** Drives view properties from the legacy view-animation clock, independently of animator scale. */
internal object ViewMotion {
    fun animate(
        view: View,
        durationMs: Long,
        interpolator: Interpolator = DecelerateInterpolator(),
        alpha: Float = view.alpha,
        translationX: Float = view.translationX,
        translationY: Float = view.translationY,
        translationZ: Float = view.translationZ,
        scaleX: Float = view.scaleX,
        scaleY: Float = view.scaleY,
        rotation: Float = view.rotation,
        startOffsetMs: Long = 0L,
        onFrame: ((Float) -> Unit)? = null,
        onEnd: (() -> Unit)? = null,
    ): Animation {
        view.clearAnimation()

        val fromAlpha = view.alpha
        val fromTranslationX = view.translationX
        val fromTranslationY = view.translationY
        val fromTranslationZ = view.translationZ
        val fromScaleX = view.scaleX
        val fromScaleY = view.scaleY
        val fromRotation = view.rotation

        val animation = object : Animation() {
            init {
                duration = durationMs
                startOffset = startOffsetMs
                setInterpolator(interpolator)
            }

            override fun applyTransformation(interpolatedTime: Float, transformation: Transformation) {
                view.alpha = lerp(fromAlpha, alpha, interpolatedTime)
                view.translationX = lerp(fromTranslationX, translationX, interpolatedTime)
                view.translationY = lerp(fromTranslationY, translationY, interpolatedTime)
                view.translationZ = lerp(fromTranslationZ, translationZ, interpolatedTime)
                view.scaleX = lerp(fromScaleX, scaleX, interpolatedTime)
                view.scaleY = lerp(fromScaleY, scaleY, interpolatedTime)
                view.rotation = lerp(fromRotation, rotation, interpolatedTime)
                onFrame?.invoke(interpolatedTime)
            }
        }

        animation.setAnimationListener(object : Animation.AnimationListener {
            override fun onAnimationStart(animation: Animation) = Unit

            override fun onAnimationRepeat(animation: Animation) = Unit

            override fun onAnimationEnd(animation: Animation) {
                view.alpha = alpha
                view.translationX = translationX
                view.translationY = translationY
                view.translationZ = translationZ
                view.scaleX = scaleX
                view.scaleY = scaleY
                view.rotation = rotation
                onFrame?.invoke(1f)
                onEnd?.invoke()
            }
        })
        view.startAnimation(animation)
        return animation
    }

    fun cancel(view: View) {
        view.clearAnimation()
    }

    private fun lerp(from: Float, to: Float, fraction: Float): Float = from + (to - from) * fraction
}
