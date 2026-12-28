package app.tive

import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.TemporalAdjusters

private const val MORNING = 9
private const val EVENING = 18

/** When a chat that is put away may come back: what is said, and the time in milliseconds. */
fun laterTimes(now: LocalDateTime = LocalDateTime.now(), zone: ZoneId = ZoneId.systemDefault()): List<Pair<String, Long>> {
    fun millis(at: LocalDateTime) = at.atZone(zone).toInstant().toEpochMilli()
    val today = now.toLocalDate()
    val evening = today.atTime(EVENING, 0)
    return listOfNotNull(
        "In an hour" to now.plusHours(1),
        // Not one that is almost here.
        ("This evening" to evening).takeIf { now.plusHours(1) < evening },
        "Tomorrow morning" to today.plusDays(1).atTime(MORNING, 0),
        "Next week" to today.with(TemporalAdjusters.next(DayOfWeek.MONDAY)).atTime(MORNING, 0),
    ).map { (name, at) -> name to millis(at) }
}

/** Such as "18:00", "Mon 09:00", or that it waits for its agent. */
fun comesBack(later: Later): String {
    val until = later.until ?: return "when done"
    val at = Instant.ofEpochMilli(until).atZone(ZoneId.systemDefault())
    val isToday = at.toLocalDate() == java.time.LocalDate.now()
    return at.format(DateTimeFormatter.ofPattern(if (isToday) "HH:mm" else "EEE HH:mm"))
}
