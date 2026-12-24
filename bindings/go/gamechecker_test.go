package gamechecker

import (
	"os"
	"strings"
	"testing"
)

// GAMECHECKER_TEST_FILES: ROMs to try, separated by the OS path list separator.
func TestIdentify(t *testing.T) {
	gc, err := Open("", "")
	if err != nil {
		t.Skip(err)
	}
	defer gc.Close()
	for _, p := range strings.Split(os.Getenv("GAMECHECKER_TEST_FILES"), string(os.PathListSeparator)) {
		if p == "" {
			continue
		}
		g, err := gc.Identify(p)
		if err != nil {
			t.Fatal(err)
		}
		name := "-"
		if g.Name != nil {
			name = *g.Name
		}
		t.Logf("%-10s %s", g.Certainty, name)
		if art, err := gc.Artwork(g); err != nil || art == nil {
			t.Fatal("artwork", err)
		}
	}
	if _, err := gc.Identify("/nonexistent/file.gba"); err == nil {
		t.Fatal("a missing file should fail")
	}
}

func TestMisc(t *testing.T) {
	if !strings.HasSuffix(SystemIcons("snes", "")["game"], "System-content.png") {
		t.Fatal("icons")
	}
	if s, err := Sources("", ""); err != nil || len(s) != 2 {
		t.Fatal("sources", err)
	}
	if Update("nope", "", "") == nil {
		t.Fatal("unknown source should fail")
	}
	if Version() == "" {
		t.Fatal("version")
	}
}

func TestRetroAchievementsKey(t *testing.T) {
	if os.Getenv("GAMECHECKER_RA_KEY") != "" {
		t.Skip("$GAMECHECKER_RA_KEY is set")
	}
	SetRetroAchievementsKey("dummy")
	if !HasRetroAchievementsKey() {
		t.Fatal("key not set")
	}
	SetRetroAchievementsKey("")
	if HasRetroAchievementsKey() {
		t.Fatal("key not forgotten")
	}
}
