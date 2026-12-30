package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class WebMediaKindsTest {
    @Test
    fun anImageElementPointingAtVideoBytesReportsVideo() {
        assertEquals(
            WebMediaKind.VIDEO,
            WebMediaKinds.refine(WebMediaKind.IMAGE, "https://example.com/clip.mp4"),
        )
        assertEquals(
            WebMediaKind.VIDEO,
            WebMediaKinds.refine(WebMediaKind.IMAGE, "https://example.com/clip.webm?token=1"),
        )
    }

    @Test
    fun anImageElementPointingAtAudioBytesReportsAudio() {
        assertEquals(
            WebMediaKind.AUDIO,
            WebMediaKinds.refine(WebMediaKind.IMAGE, "https://example.com/track.mp3"),
        )
    }

    @Test
    fun ordinaryImagesAndDataImagesKeepTheirKind() {
        assertEquals(
            WebMediaKind.IMAGE,
            WebMediaKinds.refine(WebMediaKind.IMAGE, "https://example.com/photo.jpg"),
        )
        assertEquals(
            WebMediaKind.VIDEO,
            WebMediaKinds.refine(WebMediaKind.IMAGE, "data:video/mp4;base64,AAAA"),
        )
        assertEquals(
            WebMediaKind.LINK,
            WebMediaKinds.refine(WebMediaKind.LINK, "https://example.com/page.mp4"),
        )
    }
}
