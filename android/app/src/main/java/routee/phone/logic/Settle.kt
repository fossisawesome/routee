package routee.phone.logic

/** Faster than this (pixels a second) is a fling, and goes where it points. */
private const val FLING = 600f

/** Where something dragged lands when let go: [fraction] is how open it is, [velocity] opens. */
fun settlesOpen(fraction: Float, velocity: Float): Boolean = when {
    velocity > FLING -> true
    velocity < -FLING -> false
    else -> fraction > 0.5f
}
