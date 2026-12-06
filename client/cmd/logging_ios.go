//go:build ios

package main

import (
	"io"
	"os"
	"strings"

	"usbridge-client/internal/service"
)

// syslogWriter mirrors every log line into the device syslog (NSLog), the only
// stream that reaches idevicesyslog from a TestFlight build; stdout goes nowhere.
type syslogWriter struct{}

func (syslogWriter) Write(p []byte) (int, error) {
	service.Syslog(strings.TrimRight(string(p), "\r\n"))
	return len(p), nil
}

func setupPlatformLogOutput(logFile *os.File) (io.Writer, error) {
	if logFile == nil {
		return syslogWriter{}, nil
	}
	return io.MultiWriter(syslogWriter{}, logFile), nil
}
