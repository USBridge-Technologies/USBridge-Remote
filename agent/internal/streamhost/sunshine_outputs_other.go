//go:build !windows

package streamhost

func (b *sunshineBackend) sunshineOutputs() []windowsOutput { return nil }
