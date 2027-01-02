package service

import (
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// TestAudioShedRule runs audio_shed.h through the host C compiler: the queue
// bound every platform's audio output relies on to keep capture-card clock
// drift and Wi-Fi bursts from growing into lag.
func TestAudioShedRule(t *testing.T) {
	cc, err := exec.LookPath("cc")
	if err != nil {
		t.Skip("no C compiler")
	}
	dir := t.TempDir()
	src := filepath.Join(dir, "shed.c")
	abs, _ := filepath.Abs("audio_shed.h")
	prog := `#include "` + abs + `"
#include <stdio.h>
int g_audio_smooth_level = 0;
int main(void) {
    int fails = 0;
#define EXPECT(c) do { if (!(c)) { printf("FAIL: %s\n", #c); fails++; } } while (0)
    /* low-latency end (levels 0 and 1): 40 ms prebuffer, shed past 80 ms */
    EXPECT(audio_prebuffer_ms() == 40);
    EXPECT(!audio_should_shed(3840, 48000, 0));   /* exactly 80 ms: keep */
    EXPECT( audio_should_shed(3841, 48000, 0));   /* past 80 ms: shed */
    EXPECT(!audio_should_shed(0, 48000, 0));
    EXPECT(!audio_should_shed(5000, 48000, 5760)); /* device floor wins */
    EXPECT( audio_should_shed(5761, 48000, 5760));
    EXPECT(!audio_should_shed(3840, 48000, 960));  /* smaller floor ignored */
    /* smoothest end: rides out a 120 ms Wi-Fi stall, sheds past 160 ms */
    g_audio_smooth_level = 4;
    EXPECT(audio_prebuffer_ms() == 120);
    EXPECT(!audio_should_shed(7680, 48000, 0));
    EXPECT( audio_should_shed(7681, 48000, 0));
    EXPECT(120 + AUDIO_SHED_HEADROOM_MS <= AUDIO_QUEUE_MAX_MS);
    /* every level queues at least as much as the one before */
    for (int l = 1; l <= 4; l++) EXPECT(AUDIO_PREBUFFER_MS[l] >= AUDIO_PREBUFFER_MS[l - 1]);
    /* squeezed above the target only, and then the same sound, a little shorter */
    EXPECT(audio_squeezed(5760, 5760, 48000, 480) == 480);
    EXPECT(audio_squeezed(5761, 5760, 48000, 480) == 478);
    EXPECT(audio_squeezed(7000, 5760, 48000, 480) == 476);
    EXPECT(audio_squeezed(5761, 5760, 48000, 120) == 120);
    /* the target: up by 10 ms after an underrun, down by half of what was never used */
    EXPECT(audio_next_target(1920, 0, 1, 48000, 1152, 5760) == 2400);
    EXPECT(audio_next_target(5600, 0, 1, 48000, 1152, 5760) == 5760);
    EXPECT(audio_next_target(1920, 976, 0, 48000, 1152, 5760) == 1720);
    EXPECT(audio_next_target(1920, 300, 0, 48000, 1152, 5760) == 1920);
    EXPECT(audio_next_target(1200, 1100, 0, 48000, 1152, 5760) == 1152);
    int16_t pcm[960];
    for (int i = 0; i < 480; i++) { pcm[i * 2] = (int16_t)(i * 60); pcm[i * 2 + 1] = (int16_t)(-i * 60); }
    audio_squeeze(pcm, 480, 478, 2);
    EXPECT(pcm[0] == 0 && pcm[477 * 2] == 479 * 60 && pcm[477 * 2 + 1] == -479 * 60);
    for (int i = 1; i < 478; i++) EXPECT(pcm[i * 2] - pcm[i * 2 - 2] >= 59 && pcm[i * 2] - pcm[i * 2 - 2] <= 62 && pcm[i * 2] + pcm[i * 2 + 1] == 0);
    g_audio_smooth_level = 99; /* out of range clamps */
    EXPECT(audio_prebuffer_ms() == 120);
    return fails;
}
`
	if err := os.WriteFile(src, []byte(prog), 0o644); err != nil {
		t.Fatal(err)
	}
	bin := filepath.Join(dir, "shed")
	if out, err := exec.Command(cc, "-o", bin, src).CombinedOutput(); err != nil {
		t.Fatalf("compile: %v\n%s", err, out)
	}
	if out, err := exec.Command(bin).CombinedOutput(); err != nil {
		t.Fatalf("audio_should_shed: %v\n%s", err, out)
	}
}

func readSource(t *testing.T, path string) string {
	t.Helper()
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

// TestAudioPlatformsUseShedRule: every platform output goes through the
// shared rule (Linux and Apple via moonlight_cgo_shared.h).
func TestAudioPlatformsUseShedRule(t *testing.T) {
	for _, f := range []string{"moonlight_cgo_android.go", "moonlight_cgo_windows.go", "moonlight_cgo_shared.h"} {
		if !strings.Contains(readSource(t, f), `#include "audio_shed.h"`) {
			t.Errorf("%s does not include audio_shed.h", f)
		}
	}
	for _, f := range []string{"moonlight_cgo_android.go", "moonlight_cgo_windows.go", "moonlight_cgo_linux.go", "moonlight_cgo_apple.go"} {
		if !strings.Contains(readSource(t, f), "audio_should_shed(") {
			t.Errorf("%s no longer sheds audio past the queue bound", f)
		}
	}
}

// TestAndroidAudioNoCrackleRegressions pins the three AAudio settings whose
// loss was audible:
//   - LOW_LATENCY with the room it has by itself: ~32 ms underran 5-15x/s over
//     Wi-Fi (387 XRuns in a session's first 35 s) -> crackle.
//   - shedding before the stream has played anything, or below its buffer
//     size: a shared stream never starts -> silence right after connecting.
func TestAndroidAudioNoCrackleRegressions(t *testing.T) {
	src := readSource(t, "moonlight_cgo_android.go")
	if !strings.Contains(src, "AAudioStreamBuilder_setBufferCapacityInFrames(") || !regexp.MustCompile(`LOW_LATENCY && capacity < sample_rate \* 80 / 1000\)`).MatchString(src) {
		t.Error("LOW_LATENCY must ask for more room than it has by itself, and give way to NONE without it")
	}
	if !strings.Contains(src, "read > 0 && audio_should_shed(") {
		t.Error("Android shed must wait until the stream has played (framesRead > 0)")
	}
	if !regexp.MustCompile(`audio_should_shed\([^;]*AAudioStream_getBufferSizeInFrames\(g_aa_stream\)\)`).MatchString(src) {
		t.Error("Android shed floor must be the stream's buffer size")
	}
}

// TestRtpAudioQueueWaitsForLateAudio: the fork waits 60 ms for out-of-order
// audio; upstream's 10 ms gave up on Wi-Fi-delayed packets that were still
// coming, turning them into concealment.
func TestRtpAudioQueueWaitsForLateAudio(t *testing.T) {
	b, err := os.ReadFile("../../moonlight-common-c/src/RtpAudioQueue.h")
	if err != nil {
		t.Skip("moonlight-common-c submodule not checked out")
	}
	if !regexp.MustCompile(`#define\s+RTPQ_OOS_WAIT_TIME_MS\s+60\b`).Match(b) {
		t.Error("RTPQ_OOS_WAIT_TIME_MS must stay 60")
	}
}
