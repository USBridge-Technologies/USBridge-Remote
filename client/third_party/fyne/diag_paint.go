package fyne

import "sync/atomic"

// Paint counters of the mobile driver (frames painted and time spent in them),
// read by the app's diagnostics; the driver only ever adds to them.
var (
	DiagPaintCount atomic.Int64
	DiagPaintNanos atomic.Int64
)
