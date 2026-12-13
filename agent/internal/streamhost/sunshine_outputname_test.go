package streamhost

import "testing"

func TestAdaptedOutputName(t *testing.T) {
	devices := []windowsOutput{{id: "{aaa}", gdi: `\\.\DISPLAY2`}}
	for _, c := range []struct {
		rubylight     bool
		current, want string
	}{
		{true, "{AAA}", `\\.\DISPLAY2`},
		{true, "{gone}", ""},
		{true, `\\.\DISPLAY1`, `\\.\DISPLAY1`},
		{true, "", ""},
		{false, `\\.\DISPLAY2`, "{aaa}"},
		{false, `\\.\DISPLAY9`, ""},
		{false, "{aaa}", "{aaa}"},
	} {
		if got := adaptedOutputName(c.rubylight, c.current, devices); got != c.want {
			t.Errorf("adaptedOutputName(%v, %q) = %q, want %q", c.rubylight, c.current, got, c.want)
		}
	}
}
