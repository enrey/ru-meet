package io.github.enrey.rumeet.phone

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.enrey.rumeet.core.Flash

private const val PIVOT = 0.36f
private const val AROUND = 90

private fun TextLayoutResult.pivotAt(index: Int) = getBoundingBox(index).center.x

@Composable
fun FlashView(flash: Flash, text: String, active: Boolean, modifier: Modifier, toggle: () -> Unit) {
    val measurer = rememberTextMeasurer(64)
    val colors = MaterialTheme.colorScheme
    val style = MaterialTheme.typography.headlineMedium.copy(color = colors.onBackground, fontWeight = FontWeight.SemiBold)
    val word = buildAnnotatedString {
        append(flash.text)
        addStyle(SpanStyle(colors.error), flash.pivot, flash.pivot + 1)
    }
    Box(modifier.fillMaxWidth().clickable(onClickLabel = if (active) "Пауза" else "Продолжить", onClick = toggle)) {
        Canvas(Modifier.fillMaxWidth().height(150.dp).align(Alignment.Center).semantics { contentDescription = "Слово: ${flash.text}" }) {
            fun measure(size: TextUnit) = measurer.measure(word, style.copy(fontSize = size, lineHeight = size * 1.2f), softWrap = false, maxLines = 1)
            val x = size.width * PIVOT
            val largest = measure(46.sp)
            val left = largest.pivotAt(flash.pivot)
            val right = largest.size.width - left
            val fit = minOf(1f, x / left.coerceAtLeast(1f), (size.width - x) / right.coerceAtLeast(1f))
            val shown = if (fit < 1f) measure(46.sp * fit * 0.98f) else largest
            val notch = 16.dp.toPx()
            val line = 2.dp.toPx()
            for ((edge, inside) in listOf(0f to notch, size.height to size.height - notch)) {
                drawLine(colors.outlineVariant, Offset(0f, edge), Offset(size.width, edge), line)
                drawLine(colors.onSurfaceVariant, Offset(x, edge), Offset(x, inside), line)
            }
            drawText(shown, topLeft = Offset(x - shown.pivotAt(flash.pivot), (size.height - shown.size.height) / 2))
        }
        if (!active) {
            val from = if (flash.from <= AROUND) 0 else text.indexOf(' ', flash.from - AROUND) + 1
            val to = if (flash.to + AROUND >= text.length) text.length else text.lastIndexOf(' ', flash.to + AROUND).coerceAtLeast(flash.to)
            Text(
                buildAnnotatedString {
                    if (from > 0) append("… ")
                    val shift = length - from
                    append(text.substring(from, to))
                    if (to < text.length) append(" …")
                    addStyle(SpanStyle(colors.onBackground, fontWeight = FontWeight.SemiBold), flash.from + shift, flash.to + shift)
                },
                Modifier.fillMaxWidth().align(Alignment.BottomCenter).padding(bottom = 12.dp),
                color = colors.onSurfaceVariant,
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.bodyLarge,
            )
        }
    }
}
