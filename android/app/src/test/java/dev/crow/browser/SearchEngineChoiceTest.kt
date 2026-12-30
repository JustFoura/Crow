package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class SearchEngineChoiceTest {
    @Test
    fun customEngineValidationNeedsNameHttpUrlAndQuerySlot() {
        assertTrue(CustomEngines.validate("", "https://x.example/?q=%s") is CustomEngines.Result.Invalid)
        assertTrue(CustomEngines.validate("X", "ftp://x.example/?q=%s") is CustomEngines.Result.Invalid)
        assertTrue(CustomEngines.validate("X", "https://x.example/search") is CustomEngines.Result.Invalid)
        val valid = CustomEngines.validate(" X ", "https://x.example/?q={query}", id = "id-1")
        assertTrue(valid is CustomEngines.Result.Valid)
        val engine = (valid as CustomEngines.Result.Valid).engine
        assertEquals("X", engine.name)
        assertEquals("https://x.example/?q=a+b", engine.searchUrl("a b"))
    }

    @Test
    fun customEnginesRoundTripAndChoiceResolves() {
        val engines = listOf(
            CustomSearchEngine("one", "One", "https://one.example/?q=%s"),
            CustomSearchEngine("two", "Two", "https://two.example/?q={query}"),
        )
        assertEquals(engines, CustomEngines.decode(CustomEngines.encode(engines)))

        val choice = EngineChoice.parse("custom:two", engines)
        assertTrue(choice is EngineChoice.Custom)
        assertEquals("Two", choice.label(engines))
        assertEquals("https://two.example/?q=cats", choice.searchUrl("cats", engines))

        assertEquals(EngineChoice.GOOGLE, EngineChoice.parse("custom:missing", engines))
        assertEquals(EngineChoice.BRAVE, EngineChoice.parse("brave", engines))
        assertEquals(EngineChoice.GOOGLE, EngineChoice.parse(null, engines))
    }
}
