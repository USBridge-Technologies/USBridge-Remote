package api

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"mime/multipart"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"usbridge-client/internal/models"

	"github.com/sirupsen/logrus"
	"golang.org/x/sync/singleflight"
)

// progressReader wraps io.Reader and calls callback on read (for stream upload)
type progressReader struct {
	reader    io.Reader
	total     int64
	current   *int64
	startTime time.Time
	lastLog   time.Time
	callback  UploadProgressCallback
	mu        sync.Mutex
}

func (pr *progressReader) Read(p []byte) (int, error) {
	n, err := pr.reader.Read(p)
	if n > 0 && pr.callback != nil && pr.total > 0 {
		cur := atomic.AddInt64(pr.current, int64(n))
		pr.mu.Lock()
		now := time.Now()
		shouldUpdate := now.Sub(pr.lastLog) >= 100*time.Millisecond
		if shouldUpdate {
			pr.lastLog = now
		}
		pr.mu.Unlock()
		if shouldUpdate {
			percent := float64(cur) / float64(pr.total) * 100
			if percent > 100 {
				percent = 100
			}
			elapsed := now.Sub(pr.startTime).Seconds()
			var speed float64
			if elapsed > 0 {
				speed = float64(cur) / elapsed / 1024 / 1024
			}
			remaining := pr.total - cur
			var eta time.Duration
			if elapsed > 0 && cur > 0 && remaining > 0 {
				eta = time.Duration(float64(remaining)/(float64(cur)/elapsed)) * time.Second
			}
			pr.callback(percent, cur, pr.total, speed, eta)
		}
	}
	return n, err
}

// USBClient HTTP client for USBridge 2 API
type USBClient struct {
	baseURL               string
	httpClient            *http.Client
	apiKey                string
	apiSecret             []byte
	guestSigner           GuestSigner
	transportErrorHandler func(error)
	cursorUpdateHandler   func(models.CursorState)
	// getFlight merges identical in-flight GETs: several widgets ask the
	// device for /api/device/info or /api/video/info at the same moment on
	// connect, and a guest shares one source IP with the board's rate limit.
	getFlight            singleflight.Group
	transportErrorMu     sync.Mutex
	transportErrorCount  int
	lastTransportErrorAt time.Time

	// openDataChannel, when set, lets every request this client makes ride
	// the WebRTC PeerConnection's "api-tunnel" DataChannel instead of a
	// direct fetch() -- see SetOpenDataChannel's own doc comment.
	openDataChannel func(label string) (net.Conn, error)

	// accessCaps caches the guestauth.Cap bitmask returned by /api/auth/sync
	// so the UI can hide controls (such as Make it the main display / Turn
	// other monitors off) that the connected scoped token does not hold.
	accessCaps    atomic.Uint32
	accessCapsSet atomic.Bool
}

func NewUSBClient(host string, port int, timeout int) *USBClient {
	return NewUSBClientWithHTTPClient(host, port, timeout, &http.Client{
		Timeout: time.Duration(timeout) * time.Second,
		Transport: &http.Transport{
			Proxy:        http.ProxyURL(nil), // Explicitly disable proxy — nil field uses ProxyFromEnvironment which calls WinHTTP COM on Windows and crashes
			TLSNextProto: make(map[string]func(authority string, c *tls.Conn) http.RoundTripper),
		},
	})
}

// isLoopbackHost reports whether destHost (an IP, optionally with a ":port"
// suffix) is a loopback address. Loopback destinations never route through a
// VPN/Tailscale interface, so the LAN-interface-pinning tricks in
// buildDirectDialer/findLANSourceIP have nothing to route around for them --
// applying those tricks anyway forces the socket onto a physical interface
// that can't reach loopback at all, which fails outright (macOS: connect()
// returns EADDRNOTAVAIL "can't assign requested address").
// isTailnetDestHost: destHost (with or without a port) is a Tailscale address
// (100.64.0.0/10). The direct dialers leave such a socket to the OS route --
// the system Tailscale's interface -- instead of pinning it to the LAN
// interface, which would send it where the tailnet isn't.
func isTailnetDestHost(destHost string) bool {
	host := destHost
	if h, _, err := net.SplitHostPort(destHost); err == nil {
		host = h
	}
	ip := net.ParseIP(host).To4()
	return ip != nil && ip[0] == 100 && ip[1]&0xC0 == 64
}

func isLoopbackHost(destHost string) bool {
	host := destHost
	// destHost may or may not carry a port; net.SplitHostPort handles both
	// "host:port" and bracketed IPv6 ("[::1]:port") correctly, unlike a naive
	// strings.Split on ":" (which mis-splits any bare IPv6 address such as
	// "::1" into empty/garbage segments).
	if h, _, err := net.SplitHostPort(destHost); err == nil {
		host = h
	}
	if host == "localhost" {
		return true
	}
	ip := net.ParseIP(host)
	return ip != nil && ip.IsLoopback()
}

// findLANSourceIP returns a local IPv4 address that can reach destHost directly
// (not via Tailscale or other VPN). Prefers addresses in the same subnet.
func findLANSourceIP(destHost string) net.IP {
	destIP := net.ParseIP(strings.Split(destHost, ":")[0])
	if destIP == nil {
		return nil
	}
	destIP = destIP.To4()
	if destIP == nil {
		return nil
	}

	tailscale := net.IPNet{IP: net.ParseIP("100.64.0.0").To4(), Mask: net.CIDRMask(10, 32)}

	ifaces, err := net.Interfaces()
	if err != nil {
		return nil
	}

	var fallback net.IP
	for _, iface := range ifaces {
		if iface.Flags&net.FlagUp == 0 || iface.Flags&net.FlagLoopback != 0 {
			continue
		}
		addrs, _ := iface.Addrs()
		for _, addr := range addrs {
			ipNet, ok := addr.(*net.IPNet)
			if !ok {
				continue
			}
			ip := ipNet.IP.To4()
			if ip == nil || tailscale.Contains(ip) || ip[0] == 169 {
				continue
			}
			// Same subnet as destination — ideal match
			if ipNet.Contains(destIP) {
				return ip
			}
			if fallback == nil {
				fallback = ip
			}
		}
	}
	return fallback
}

func NewUSBClientWithHTTPClient(host string, port int, timeout int, httpClient *http.Client) *USBClient {
	return NewUSBClientWithScheme("http", host, port, timeout, httpClient)
}

// NewUSBClientWithScheme is NewUSBClientWithHTTPClient with an explicit
// scheme -- the browser (wasm) build needs "https" (see
// usb_client_direct_wasm.go's NewDirectUSBClient) when the page itself was
// loaded over https: a plain http:// baseURL there gets silently blocked
// as mixed content (no click-through the way a top-level https:// cert
// warning has). Desktop-native builds never call this with anything but
// "http" -- there is no browser sandbox to trip mixed-content blocking,
// and no code here trusts a self-signed/device-wildcard cert for "https"
// to even be meaningful outside the wasm build.
func NewUSBClientWithScheme(scheme, host string, port int, timeout int, httpClient *http.Client) *USBClient {
	if httpClient == nil {
		httpClient = &http.Client{
			Timeout: time.Duration(timeout) * time.Second,
			Transport: &http.Transport{
				Proxy:        http.ProxyURL(nil), // Explicitly disable proxy — nil field uses ProxyFromEnvironment which calls WinHTTP COM on Windows and crashes
				TLSNextProto: make(map[string]func(authority string, c *tls.Conn) http.RoundTripper),
			},
		}
	} else if timeout > 0 && httpClient.Timeout == 0 {
		httpClient.Timeout = time.Duration(timeout) * time.Second
	}
	// "host:port" (an agent listening on another port than the default,
	// typed in or from its QR/link) wins over the default port.
	if h, p, err := net.SplitHostPort(strings.TrimSpace(host)); err == nil {
		if n, err := strconv.Atoi(p); err == nil && n > 0 && n <= 65535 {
			host, port = h, n
		}
	}
	return &USBClient{
		baseURL:    fmt.Sprintf("%s://%s", scheme, net.JoinHostPort(host, strconv.Itoa(port))),
		httpClient: httpClient,
	}
}

func (c *USBClient) SetOnTransportError(handler func(error)) {
	c.transportErrorHandler = handler
}

func (c *USBClient) SetCursorUpdateHandler(handler func(models.CursorState)) {
	c.cursorUpdateHandler = handler
}

// SetOpenDataChannel wires this client's requests to prefer the WebRTC
// PeerConnection's "api-tunnel" DataChannel over a direct fetch() whenever
// one can be opened -- the same optional-interface-probe pattern already
// used for browser USB/gamepad/pen passthrough and clipboard sync (see
// ClipboardSync.SetOpenDataChannel's doc comment). fn is wired
// unconditionally from gui.attachUSBClient regardless of connection mode
// (mw.videoClient's OpenDataChannel is a real method on every platform, see
// service.VideoClient's doc comment), and webrtcAPITransport.RoundTrip only
// actually uses the tunnel once fn succeeds -- which it can't until a
// WebRTC PeerConnection exists -- falling back to the client's original
// transport otherwise.
//
// That fallback is always kept, on every platform: by the time
// attachUSBClient runs at all, gui.doConnectWithProtocol has *already*
// proven this exact client's direct fetch()/dial works (every connect path
// -- Direct, Tailscale, Auto -- calls TestConnectionWithContext through a
// scheme-matched NewDirectUSBClient before ever reaching attachUSBClient;
// see that function's own doc comment on why the wasm build's scheme
// already avoids mixed-content blocking). Disabling this fallback on wasm
// was tried and reverted: it broke verifyActiveConnectionWithContext's own
// GetDeviceInfoWithContext call -- which runs through this exact transport,
// moments after the connect flow's own proof that fetch works -- for every
// ordinary LAN/Tailscale browser session, since the DataChannel is never
// open that early (no video/control connection exists until the user
// presses Start). Confirmed live: "connection verification failed ...
// webrtc api transport: open data channel: webrtc video: not connected"
// on a same-LAN connect that had just passed its own reachability check
// seconds earlier.
func (c *USBClient) SetOpenDataChannel(fn func(label string) (net.Conn, error)) {
	c.openDataChannel = fn
	if fn == nil || c.httpClient == nil {
		return
	}
	c.httpClient.Transport = &webrtcAPITransport{
		openDataChannel: fn,
		fallback:        c.httpClient.Transport,
	}
}

func (c *USBClient) noteSuccessfulTransportRequest() {
	c.transportErrorMu.Lock()
	c.transportErrorCount = 0
	c.lastTransportErrorAt = time.Time{}
	c.transportErrorMu.Unlock()
}

func (c *USBClient) shouldNotifyTransportError(err error) bool {
	if err == nil || !IsConnectionLostError(err) {
		return false
	}

	c.transportErrorMu.Lock()
	defer c.transportErrorMu.Unlock()

	now := time.Now()

	// Ignore duplicate error notifications that land in the same concurrent batch (within 500ms).
	if !c.lastTransportErrorAt.IsZero() && now.Sub(c.lastTransportErrorAt) < 500*time.Millisecond {
		logrus.Debugf("⚠️ [TRANSPORT-ERR] Suppressing duplicate batch error (%v) within 500ms window of previous error", err)
		return false
	}

	if !c.lastTransportErrorAt.IsZero() && now.Sub(c.lastTransportErrorAt) > 4*time.Second {
		c.transportErrorCount = 0
	}

	c.transportErrorCount++
	c.lastTransportErrorAt = now

	logrus.Warnf("⚠️ [TRANSPORT-ERR] Error count (%d/3) within 4s window: %v", c.transportErrorCount, err)

	// Do not break active connection due to a single background HTTP failure.
	return c.transportErrorCount >= 3
}

// GetStatus gets system status
func (c *USBClient) GetStatus() (*models.USBStatus, error) {
	resp, err := c.makeRequest("GET", "/api/status", nil)
	if err != nil {
		return nil, err
	}
	logrus.Infof("📦 [API-ISO-SPACE] raw response: %s", string(resp))

	var status models.USBStatus
	if err := json.Unmarshal(resp, &status); err != nil {
		return nil, fmt.Errorf("failed to parse status: %v", err)
	}

	return &status, nil
}

// GetServiceStatus gets service status
func (c *USBClient) GetServiceStatus() (*models.APIResponse, error) {
	resp, err := c.makeRequest("GET", "/api/service/status", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	return &apiResp, nil
}

// StartDevice starts device (keyboard or device) - legacy API for compatibility
func (c *USBClient) StartDevice(request *models.DeviceStartRequest) (*models.APIResponse, error) {
	// Convert to new array format
	batchRequest := models.DeviceStartBatchRequest{*request}
	return c.StartDevicesBatch(batchRequest)
}

// StartDevicesBatch starts multiple devices via DeviceRequest array (Full Replace)
func (c *USBClient) StartDevicesBatch(requests models.DeviceStartBatchRequest) (*models.APIResponse, error) {
	return c.StartDevicesBatchWithMerge(requests, false)
}

// StartDevicesBatchWithMerge starts multiple devices and optionally merges with currently connected ones
func (c *USBClient) StartDevicesBatchWithMerge(requests models.DeviceStartBatchRequest, merge bool) (*models.APIResponse, error) {
	var payload interface{}
	if merge {
		payload = map[string]interface{}{
			"merge":   true,
			"devices": requests,
		}
	} else {
		// For backward compatibility or if merge=false, either an object or an array can be sent.
		// New API supports object with merge: false
		payload = map[string]interface{}{
			"merge":   false,
			"devices": requests,
		}
	}

	requestJSON, err := json.Marshal(payload)
	if err != nil {
		return nil, fmt.Errorf("failed to marshal request: %v", err)
	}

	url := c.baseURL + "/api/device/start"
	logrus.Infof("🚀 [API-START-DEVICES] POST %s (merge=%v)", url, merge)
	logrus.Infof("   📤 [API-START-DEVICES] Request body (JSON): %s", string(requestJSON))
	for i, req := range requests {
		logrus.Infof("   📤 [API-START-DEVICES] Device %d: device=%s", i+1, req.Device)
		if req.Device == "mouse" {
			logrus.Infof("      🖱️ pointer type=%q (mouse=touchpad, touchscreen=touchscreen, absolute=absolute)", req.Type)
		}
		if req.Device == "rndis" {
			logrus.Infof("      🌐 rndis_mode=%q", req.RNDISMode)
		}
		if req.Device == "drive" {
			if req.Port > 0 {
				logrus.Infof("      NBD: server=%s, port=%d, export=%s", req.Server, req.Port, req.ExportName)
			} else {
				logrus.Infof("      Local: %s", req.Server)
			}
		}
	}

	// 200 = synchronous success, 202 = Accepted (mounting in background)
	respBody, statusCode, err := c.makeRequestWithAcceptStatuses("POST", "/api/device/start", requestJSON, []int{http.StatusOK, http.StatusAccepted})
	if err != nil {
		logrus.Errorf("❌ [API-START-DEVICES] Request failed: %v", err)
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(respBody, &apiResp); err != nil {
		logrus.Errorf("❌ [API-START-DEVICES] Failed to parse response: %v, body=%s", err, string(respBody))
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	logrus.Infof("✅ [API-START-DEVICES] Server response: HTTP %d, success=%v, message=%s", statusCode, apiResp.Success, apiResp.Message)
	if !apiResp.Success {
		return nil, fmt.Errorf("failed to start devices: %s", apiResp.Message)
	}

	if statusCode == http.StatusAccepted {
		logrus.Infof("⏳ [API-START-DEVICES] 202 Accepted: mounting in background, waiting up to 30s...")

		mountTimeout := time.NewTimer(30 * time.Second)
		pollTicker := time.NewTicker(1 * time.Second)
	pollLoop:
		for {
			select {
			case <-mountTimeout.C:
				pollTicker.Stop()
				logrus.Warnf("⚠️ [API-START-DEVICES] Timed out waiting for mount to complete")
				break pollLoop
			case <-pollTicker.C:
				pollCtx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
				info, pollErr := c.GetDeviceInfoWithContext(pollCtx)
				cancel()
				if pollErr != nil {
					logrus.Warnf("⚠️ [API-START-DEVICES] Error polling device info: %v", pollErr)
					continue pollLoop
				}
				if !info.MountInProgress {
					mountTimeout.Stop()
					pollTicker.Stop()
					if info.LastMountError != "" {
						logrus.Errorf("❌ [API-START-DEVICES] Mount error: %s", info.LastMountError)
						return nil, fmt.Errorf("mount error: %s", info.LastMountError)
					}
					logrus.Infof("✅ [API-START-DEVICES] Mount completed successfully")
					break pollLoop
				}
			}
		}
	}

	logrus.Infof("✅ Successfully started %d devices", len(requests))
	return &apiResp, nil
}

// StopDevice stops device by ID - legacy API for compatibility
func (c *USBClient) StopDevice(deviceID int) error {
	// In the new API, all devices are stopped with a single request
	return c.StopAllDevices()
}

// StopAllDevices stops all devices (new API)
func (c *USBClient) StopAllDevices() error {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	return c.StopAllDevicesWithContext(ctx)
}

func (c *USBClient) StopAllDevicesWithContext(ctx context.Context) error {
	logrus.Infof("🛑 Stopping all devices")

	resp, err := c.makeRequestWithContext(ctx, "POST", "/api/device/stop", nil, nil)
	if err != nil {
		logrus.Errorf("❌ [API-STOP] Request failed: %v", err)
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to stop devices: %s", apiResp.Message)
	}

	logrus.Infof("✅ All devices stopped")
	return nil
}

// GetDeviceInfo gets device information (new API)
func (c *USBClient) GetDeviceInfo() (*models.DeviceInfoResponse, error) {
	return c.GetDeviceInfoWithContext(context.Background())
}

func (c *USBClient) GetDeviceInfoWithContext(ctx context.Context) (*models.DeviceInfoResponse, error) {
	resp, err := c.makeRequestWithContext(ctx, "GET", "/api/device/info", nil, nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get device information: %s", apiResp.Message)
	}

	// Parse data into DeviceInfoResponse
	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to marshal data: %v", err)
	}

	var deviceInfo models.DeviceInfoResponse
	if err := json.Unmarshal(dataBytes, &deviceInfo); err != nil {
		return nil, fmt.Errorf("failed to parse device information: %v", err)
	}
	for _, d := range deviceInfo.Devices {
		logrus.Debugf("🔎 [API-DEVICE-INFO] device=%s type=%s status=%s name=%s product=%s",
			d.Device, d.Type, d.Status, d.Name, d.ProductName)
	}

	return &deviceInfo, nil
}

// GetLocalDrives gets local devices list.
func (c *USBClient) GetLocalDrives() (*models.LocalDrivesResponse, error) {
	resp, err := c.makeRequest("GET", "/api/drives/local", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get local devices: %s", apiResp.Message)
	}

	// Parse data into LocalDrivesResponse
	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize data: %v", err)
	}

	var localDrives models.LocalDrivesResponse
	if err := json.Unmarshal(dataBytes, &localDrives); err != nil {
		return nil, fmt.Errorf("failed to parse local devices: %v", err)
	}

	return &localDrives, nil
}

// GetISOSpace gets SD card space info (btrfs partition iso/data/backup)
func (c *USBClient) GetISOSpace() (*models.ISOSpaceInfo, error) {
	resp, err := c.makeRequest("GET", "/api/iso/space", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get space info: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize data: %v", err)
	}

	var spaceInfo models.ISOSpaceInfo
	if err := json.Unmarshal(dataBytes, &spaceInfo); err != nil {
		return nil, fmt.Errorf("failed to parse space info: %v", err)
	}

	logrus.Infof("📦 [API-ISO-SPACE] parsed total=%d available=%d used=%d used_pct=%.2f dir=%s",
		spaceInfo.TotalSpace,
		spaceInfo.AvailableSpace,
		spaceInfo.UsedSpace,
		spaceInfo.UsedPercent,
		spaceInfo.ISODirectory,
	)
	return &spaceInfo, nil
}

// GetDeviceStatus gets device status (new API)
func (c *USBClient) GetUSBPassthroughStatus() (*models.USBPassthroughStatus, error) {
	resp, err := c.makeRequest("GET", "/api/usb/passthrough/status", nil)
	if err != nil {
		return nil, err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, err
	}
	raw, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, err
	}
	var st models.USBPassthroughStatus
	if err := json.Unmarshal(raw, &st); err != nil {
		return nil, err
	}
	return &st, nil
}

func (c *USBClient) InstallUSBPassthroughDrivers() (*models.APIResponse, error) {
	resp, err := c.makeRequest("POST", "/api/usb/passthrough/install", nil)
	if err != nil {
		return nil, err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, err
	}
	return &apiResp, nil
}

func (c *USBClient) OpenUSBPassthroughSession() (*models.APIResponse, error) {
	body, _ := json.Marshal(map[string]string{"action": "ready"})
	resp, err := c.makeRequest("POST", "/api/usb/passthrough/session", body)
	if err != nil {
		return nil, err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, err
	}
	return &apiResp, nil
}

// GetDeviceStatus gets device status (new API)
func (c *USBClient) GetDeviceStatus() (*models.DeviceStatusResponse, error) {
	resp, err := c.makeRequest("GET", "/api/device/status", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get device status: %s", apiResp.Message)
	}

	// Parse data into DeviceStatusResponse
	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize data: %v", err)
	}

	var deviceStatus models.DeviceStatusResponse
	if err := json.Unmarshal(dataBytes, &deviceStatus); err != nil {
		return nil, fmt.Errorf("failed to parse device status: %v", err)
	}

	return &deviceStatus, nil
}

// StartService starts USBridge 2 service (legacy API for compatibility)
func (c *USBClient) StartService() error {
	return c.startServiceWithRetry(0)
}

// startServiceWithRetry starts service with limited retries
func (c *USBClient) startServiceWithRetry(retryCount int) error {
	const maxRetries = 2

	resp, err := c.makeRequest("POST", "/api/service/start", nil)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		// Check if error is \"device or resource busy\"
		if (strings.Contains(apiResp.Message, "device or resource busy") ||
			strings.Contains(apiResp.Error, "device or resource busy") ||
			strings.Contains(apiResp.Message, "UDC") ||
			strings.Contains(apiResp.Error, "UDC")) && retryCount < maxRetries {

			logrus.Warnf("⚠️ USB gadget is busy, recovery attempt #%d/%d...", retryCount+1, maxRetries)

			// Forcefully disconnect USB gadget
			if disconnectErr := c.ForceDisconnectUSBGadget(); disconnectErr != nil {
				logrus.Warnf("⚠️ Force disconnect USB gadget error: %v", disconnectErr)
			}

			// Stopping service
			if stopErr := c.StopService(); stopErr != nil {
				logrus.Warnf("⚠️ Stop service error: %v", stopErr)
			}

			// Wait a bit
			time.Sleep(3 * time.Second)

			// Trying to start again
			logrus.Info("🔄 Retrying service start...")
			return c.startServiceWithRetry(retryCount + 1)
		}
		return fmt.Errorf("failed to start service: %s", apiResp.Message)
	}

	logrus.Info("✅ USBridge 2 service started")
	return nil
}

// StopService stops USBridge 2 service
func (c *USBClient) StopService() error {
	resp, err := c.makeRequest("POST", "/api/service/stop", nil)
	if err != nil {
		errText := strings.ToLower(err.Error())
		if strings.Contains(errText, "http error 404") || strings.Contains(errText, "404 page not found") {
			logrus.Warn("⚠️ StopService endpoint is not available on the server (HTTP 404), skipping")
			return nil
		}
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to stop service: %s", apiResp.Message)
	}

	logrus.Info("🛑 USBridge 2 service stopped")
	return nil
}

// ForceDisconnectUSBGadget forcefully disconnects USB gadget
func (c *USBClient) ForceDisconnectUSBGadget() error {
	logrus.Info("🔧 Forcefully disconnecting USB gadget...")

	resp, err := c.makeRequest("POST", "/api/usb/disconnect", nil)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		logrus.Warnf("⚠️ Force disconnect USB gadget error: %s", apiResp.Message)
		// Do not return error, as this might be normal
	}

	logrus.Info("✅ USB gadget forcefully disconnected")
	return nil
}

// RestartService restarts USBridge 2 service
func (c *USBClient) RestartService() error {
	resp, err := c.makeRequest("POST", "/api/service/restart", nil)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to restart service: %s", apiResp.Message)
	}

	logrus.Info("🔄 USBridge 2 service restarted")
	return nil
}

// GetDevices gets device list
func (c *USBClient) GetDevices() (*models.APIResponse, error) {
	resp, err := c.makeRequest("GET", "/api/devices", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	return &apiResp, nil
}

// GetSystemDevices gets bridge system devices list from /api/devices.
func (c *USBClient) GetSystemDevices() ([]models.SystemDevice, error) {
	apiResp, err := c.GetDevices()
	if err != nil {
		return nil, err
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize device list: %v", err)
	}

	var devices []models.SystemDevice
	if err := json.Unmarshal(dataBytes, &devices); err != nil {
		return nil, fmt.Errorf("failed to parse device list: %v", err)
	}

	return devices, nil
}

// GetConfig gets configuration
func (c *USBClient) GetConfig() (*models.APIResponse, error) {
	resp, err := c.makeRequest("GET", "/api/config", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	return &apiResp, nil
}

// UpdateConfig updates configuration
func (c *USBClient) UpdateConfig(config *models.ConfigRequest) error {
	configJSON, err := json.Marshal(config)
	if err != nil {
		return fmt.Errorf("failed to serialize configuration: %v", err)
	}

	resp, err := c.makeRequest("POST", "/api/config", configJSON)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to update configuration: %s", apiResp.Message)
	}

	logrus.Info("✅ USBridge 2 configuration updated")
	return nil
}

// Disconnect closes idle HTTP connections and cleans up client resources.
func (c *USBClient) Disconnect() {
	if c.httpClient != nil {
		c.httpClient.CloseIdleConnections()
	}
	logrus.Info("🔌 USBClient: connections closed")
}

// GetVideoInfo gets video information
func (c *USBClient) GetVideoInfo() (*models.APIResponse, error) {
	return c.GetVideoInfoForDevice("")
}

func (c *USBClient) GetVideoInfoForDevice(devicePath string) (*models.APIResponse, error) {
	path := "/api/video/info"
	if strings.TrimSpace(devicePath) != "" {
		path = path + "?device=" + url.QueryEscape(strings.TrimSpace(devicePath))
	}

	resp, err := c.makeRequest("GET", path, nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	return &apiResp, nil
}

// SetVideoFec sets the streamer's FEC (agents whose /api/video/info has
// "fec"). The agent restarts its streamer only when the value changed.
func (c *USBClient) SetVideoFec(percent int, auto bool) error {
	payloadBytes, _ := json.Marshal(map[string]interface{}{"percent": percent, "auto": auto})
	resp, err := c.makeRequest("POST", "/api/video/fec", payloadBytes)
	if err != nil {
		return err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("%s", apiResp.Message)
	}
	return nil
}

// SetVideoSource sets which part of the capture card's frame is the target's
// screen (agents whose /api/video/info has "source"). The agent restarts its
// streamer only when the value changed.
func (c *USBClient) SetVideoSource(source models.VideoSourceSetting) error {
	payloadBytes, _ := json.Marshal(source)
	resp, err := c.makeRequest("POST", "/api/video/source", payloadBytes)
	if err != nil {
		return err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("%s", apiResp.Message)
	}
	return nil
}

func (c *USBClient) SetVideoDevice(device, pixelFormat string) error {
	payloadBytes, _ := json.Marshal(map[string]string{"device": device, "pixel_format": pixelFormat})
	resp, err := c.makeRequest("POST", "/api/video/set_device", payloadBytes)
	if err != nil {
		return err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("failed to set video device: %s", apiResp.Message)
	}
	return nil
}

func (c *USBClient) GetVideoDevices() ([]models.SystemDevice, error) {
	resp, err := c.makeRequest("GET", "/api/video/devices", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get video devices: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize video devices list: %v", err)
	}

	var payload struct {
		Devices []models.SystemDevice `json:"devices"`
	}
	if err := json.Unmarshal(dataBytes, &payload); err != nil {
		return nil, fmt.Errorf("failed to parse video devices list: %v", err)
	}

	return payload.Devices, nil
}

// GetAudioDevices returns available ALSA audio capture devices.
func (c *USBClient) GetAudioDevices() ([]models.SystemDevice, error) {
	resp, err := c.makeRequest("GET", "/api/audio/devices", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get audio devices: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize audio devices list: %v", err)
	}

	var payload struct {
		Devices []models.SystemDevice `json:"devices"`
	}
	if err := json.Unmarshal(dataBytes, &payload); err != nil {
		return nil, fmt.Errorf("failed to parse audio devices list: %v", err)
	}

	return payload.Devices, nil
}

// GetAudioInfo returns current audio streaming status.
func (c *USBClient) GetAudioInfo() (*models.AudioInfoResponse, error) {
	resp, err := c.makeRequest("GET", "/api/audio/info", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get audio info: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize audio info: %v", err)
	}

	var info models.AudioInfoResponse
	if err := json.Unmarshal(dataBytes, &info); err != nil {
		return nil, fmt.Errorf("failed to parse audio info: %v", err)
	}

	return &info, nil
}

// StartAudio starts audio capture for the given device path.
func (c *USBClient) StartAudio(devicePath string) error {
	req := models.AudioStartRequest{DevicePath: devicePath}
	reqBytes, err := json.Marshal(req)
	if err != nil {
		return fmt.Errorf("failed to serialize audio start request: %v", err)
	}

	resp, err := c.makeRequest("POST", "/api/audio/start", reqBytes)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("failed to start audio: %s", apiResp.Message)
	}

	return nil
}

// StopAudio stops audio capture.
func (c *USBClient) StopAudio() error {
	resp, err := c.makeRequest("POST", "/api/audio/stop", nil)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("failed to stop audio: %s", apiResp.Message)
	}

	return nil
}

// BeginVideoSession tells the agent this client is about to start its stream, so a
// Windows host brings its virtual monitor up first (when that is the one streamed)
// and the stream host captures it from the first frame. Returns once it is up;
// best-effort, bounded by timeout; an older agent answers 404.
func (c *USBClient) BeginVideoSession(timeout time.Duration) error {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	_, err := c.makeRequestWithContext(ctx, "POST", "/api/video/session_start", nil, nil)
	return err
}

// EndVideoSession tells the agent this client's stream is over (it disconnects or
// quits), so a Windows host puts its monitors back at once instead of waiting to
// see the session gone. Best-effort, bounded by timeout; an older agent answers 404.
func (c *USBClient) EndVideoSession(timeout time.Duration) error {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	_, err := c.makeRequestWithContext(ctx, "POST", "/api/video/session_end", nil, nil)
	return err
}

// GuestSigner authenticates a request as a guest (guestclient.Session.Headers)
// instead of with the master key.
type GuestSigner func(ctx context.Context, method, uri string, body []byte) (map[string]string, error)

// SetGuestSigner makes every signed request carry a guest ticket and
// signature. The master key is not used while a guest signer is set.
func (c *USBClient) SetGuestSigner(f GuestSigner) { c.guestSigner = f }

// signRequest adds the authentication headers: the guest ticket and
// signature, or the master-key HMAC.
func (c *USBClient) signRequest(req *http.Request, method, endpoint string, body []byte) error {
	if endpoint == "/api/healthz" || strings.HasPrefix(endpoint, "/api/auth/qr") {
		return nil
	}
	if c.guestSigner != nil {
		h, err := c.guestSigner(req.Context(), method, endpoint, body)
		if err != nil {
			return fmt.Errorf("guest sign-in: %w", err)
		}
		for k, v := range h {
			req.Header.Set(k, v)
		}
		return nil
	}
	if len(c.apiSecret) > 0 {
		tokenID, secret, isLocal := ParseLocalToken(c.apiSecret)
		timestamp := strconv.FormatInt(time.Now().Unix(), 10)
		if isLocal {
			req.Header.Set("X-Access-Token-ID", tokenID)
		}
		req.Header.Set("X-Auth-Signature", CalculateHMACV2(method, endpoint, timestamp, string(body), secret))
		req.Header.Set("X-Auth-Timestamp", timestamp)
	}
	return nil
}

// makeRequest makes HTTP request
func (c *USBClient) makeRequest(method, endpoint string, body []byte) ([]byte, error) {
	return c.makeRequestWithContext(context.Background(), method, endpoint, body, nil)
}

// makeRequestWithContext coalesces concurrent identical GETs into one round
// trip. Only calls that overlap in time are merged (nothing is cached), so a
// read issued after a mutation always reaches the device.
func (c *USBClient) makeRequestWithContext(ctx context.Context, method, endpoint string, body []byte, headers map[string]string) ([]byte, error) {
	if c == nil {
		return nil, fmt.Errorf("usb client is nil")
	}
	if method != http.MethodGet || body != nil || len(headers) > 0 {
		return c.doRequest(ctx, method, endpoint, body, headers)
	}
	// The shared flight must not die with the first caller's context; each
	// caller still gives up on its own ctx.
	ch := c.getFlight.DoChan(endpoint, func() (interface{}, error) {
		return c.doRequest(context.WithoutCancel(ctx), method, endpoint, nil, nil)
	})
	select {
	case r := <-ch:
		if r.Err != nil {
			return nil, r.Err
		}
		return append([]byte(nil), r.Val.([]byte)...), nil
	case <-ctx.Done():
		return nil, ctx.Err()
	}
}

func (c *USBClient) doRequest(ctx context.Context, method, endpoint string, body []byte, headers map[string]string) ([]byte, error) {
	url := c.baseURL + endpoint

	var bodyReader io.Reader
	if body != nil {
		bodyReader = bytes.NewReader(body)
	}

	req, err := http.NewRequestWithContext(ctx, method, url, bodyReader)
	if err != nil {
		return nil, fmt.Errorf("request creation failed: %v", err)
	}

	if err := c.signRequest(req, method, endpoint, body); err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	if c.apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+c.apiKey)
	}
	for key, value := range headers {
		if strings.TrimSpace(key) == "" || strings.TrimSpace(value) == "" {
			continue
		}
		req.Header.Set(key, value)
	}

	reportUIBlockingRequest(method, endpoint)
	start := time.Now()
	logrus.Debugf("🌐 [HTTP-TRACE] -> %s %s", method, endpoint)

	resp, err := c.httpClient.Do(req)
	duration := time.Since(start)
	if err != nil {
		logrus.Errorf("❌ [HTTP-TRACE] <- FAIL %s %s after %v: %v", method, endpoint, duration, err)
		wrappedErr := fmt.Errorf("request failed: %v", err)
		if c.transportErrorHandler != nil && c.shouldNotifyTransportError(wrappedErr) {
			logrus.Errorf("💥 [TRANSPORT-ERR] Triggering connection lost handler for %s %s due to: %v", method, endpoint, wrappedErr)
			go c.transportErrorHandler(wrappedErr)
		}
		return nil, wrappedErr
	}
	defer resp.Body.Close()

	logrus.Debugf("✅ [HTTP-TRACE] <- OK %s %s (%d) in %v", method, endpoint, resp.StatusCode, duration)

	respBody, err := io.ReadAll(resp.Body)
	if err != nil {
		return nil, fmt.Errorf("response read failed: %v", err)
	}

	if resp.StatusCode != http.StatusOK {
		logrus.Warnf("❌ [HTTP-TRACE] <- %d %s %s: %s", resp.StatusCode, method, endpoint, strings.TrimSpace(string(respBody)))
		return nil, fmt.Errorf("HTTP error %d: %s", resp.StatusCode, string(respBody))
	}

	c.noteSuccessfulTransportRequest()
	return respBody, nil
}

func (c *USBClient) makeRequestWithHeaders(method, endpoint string, body []byte, headers map[string]string) ([]byte, error) {
	return c.makeRequestWithContext(context.Background(), method, endpoint, body, headers)
}

// PostRaw sends a POST request with a raw JSON body and returns the raw response bytes.
func (c *USBClient) PostRaw(endpoint string, body []byte) ([]byte, error) {
	return c.makeRequest("POST", endpoint, body)
}

// PostRawWithTimeout is PostRaw but the actual HTTP round trip runs on a
// dedicated one-off *http.Client using timeout, instead of c.httpClient's
// own (shared, shorter) timeout -- and does NOT mutate c.httpClient, so
// it's safe to call concurrently with any other request this same
// *USBClient is making (e.g. video/status polling using the regular
// APITimeout-based client at the same time).
//
// Added for MCPProxy: some MCP calls it forwards can legitimately run
// longer than the app's general APITimeout (15s default), which exists to
// fail FAST on a genuinely offline/unreachable device for routine
// health/status polling elsewhere -- a different, shorter budget than what
// a slow-but-working MCP call needs. Confirmed live: ui.parse tiles the
// screenshot server-side for text detection (see the device repo's
// modules/ui_parser/tile.go) and at 1920x1080 that's 6 tiles instead of
// 720p's 0 (single-shot, no tiling needed under 960px), ~20s end to end --
// which the shared 15s client cut off every time with a "device error:
// context deadline exceeded" even though the device had, in fact, finished
// and would have answered a few seconds later.
func (c *USBClient) PostRawWithTimeout(endpoint string, body []byte, timeout time.Duration) ([]byte, error) {
	url := c.baseURL + endpoint
	var bodyReader io.Reader
	if body != nil {
		bodyReader = bytes.NewReader(body)
	}

	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bodyReader)
	if err != nil {
		return nil, fmt.Errorf("request creation failed: %v", err)
	}
	if err := c.signRequest(req, http.MethodPost, endpoint, body); err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	if c.apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+c.apiKey)
	}

	// Reuse c.httpClient's Transport (only the Timeout differs): in
	// Tailscale mode it carries the embedded tsnet dialer, and a fresh
	// default Transport would dial the 100.x address through the OS
	// network stack instead -- which has no route to it when the host's
	// own Tailscale isn't up, so every MCP call timed out without ever
	// reaching the device. Sharing a Transport across Clients is safe.
	// SetOpenDataChannel already wrapped that Transport in
	// webrtcAPITransport, so only the fallback path wraps it here.
	var oneOffTransport http.RoundTripper
	if c.httpClient != nil && c.httpClient.Transport != nil {
		oneOffTransport = c.httpClient.Transport
	} else {
		oneOffTransport = &http.Transport{
			Proxy:        http.ProxyURL(nil),
			TLSNextProto: make(map[string]func(authority string, conn *tls.Conn) http.RoundTripper),
		}
		if c.openDataChannel != nil {
			oneOffTransport = &webrtcAPITransport{openDataChannel: c.openDataChannel, fallback: oneOffTransport}
		}
	}
	oneOff := &http.Client{Timeout: timeout, Transport: oneOffTransport}
	resp, err := oneOff.Do(req)
	if err != nil {
		wrappedErr := fmt.Errorf("request failed: %v", err)
		if c.transportErrorHandler != nil && c.shouldNotifyTransportError(wrappedErr) {
			go c.transportErrorHandler(wrappedErr)
		}
		return nil, wrappedErr
	}
	defer resp.Body.Close()

	respBody, err := io.ReadAll(resp.Body)
	if err != nil {
		return nil, fmt.Errorf("response read failed: %v", err)
	}

	// Unlike makeRequest's shared path, this one-off client used to return
	// respBody unchecked regardless of status code. That let a device-side
	// auth failure (401 "Unauthorized: Invalid signature", plain text, not
	// JSON) sail through PostRawWithTimeout as if it were a normal 200
	// response body -- MCPProxy.handle then wrote that text back to the MCP
	// client labeled Content-Type: application/json, which broke the
	// client's JSON-RPC parser with an opaque "Unexpected identifier
	// Unauthorized" instead of a diagnosable error. Match makeRequest's
	// behavior so callers (MCPProxy) get a real Go error to report instead.
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("HTTP error %d: %s", resp.StatusCode, string(respBody))
	}

	c.noteSuccessfulTransportRequest()
	return respBody, nil
}

// makeRequestWithAcceptStatuses makes HTTP request, accepting specified status codes as success
func (c *USBClient) makeRequestWithAcceptStatuses(method, endpoint string, body []byte, acceptStatuses []int) ([]byte, int, error) {
	return c.makeRequestWithAcceptStatusesWithContext(context.Background(), method, endpoint, body, acceptStatuses)
}

func (c *USBClient) makeRequestWithAcceptStatusesWithContext(ctx context.Context, method, endpoint string, body []byte, acceptStatuses []int) ([]byte, int, error) {
	url := c.baseURL + endpoint

	var bodyReader io.Reader
	if body != nil {
		bodyReader = bytes.NewReader(body)
	}

	req, err := http.NewRequestWithContext(ctx, method, url, bodyReader)
	if err != nil {
		return nil, 0, fmt.Errorf("request creation failed: %v", err)
	}

	if err := c.signRequest(req, method, endpoint, body); err != nil {
		return nil, 0, err
	}
	req.Header.Set("Content-Type", "application/json")
	if c.apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+c.apiKey)
	}

	resp, err := c.httpClient.Do(req)
	if err != nil {
		wrappedErr := fmt.Errorf("request failed: %v", err)
		if c.transportErrorHandler != nil && c.shouldNotifyTransportError(wrappedErr) {
			go c.transportErrorHandler(wrappedErr)
		}
		return nil, 0, wrappedErr
	}
	defer resp.Body.Close()

	respBody, err := io.ReadAll(resp.Body)
	if err != nil {
		return nil, 0, fmt.Errorf("response read failed: %v", err)
	}

	for _, code := range acceptStatuses {
		if resp.StatusCode == code {
			c.noteSuccessfulTransportRequest()
			return respBody, resp.StatusCode, nil
		}
	}
	logrus.Warnf("❌ [HTTP-TRACE] <- %d %s %s: %s", resp.StatusCode, method, endpoint, strings.TrimSpace(string(respBody)))
	return nil, resp.StatusCode, fmt.Errorf("HTTP error %d: %s", resp.StatusCode, string(respBody))
}

func IsHTTPNotFound(err error) bool {
	if err == nil {
		return false
	}
	errText := strings.ToLower(err.Error())
	return strings.Contains(errText, "http error 404") ||
		strings.Contains(errText, "http error 404") ||
		strings.Contains(errText, "404 page not found")
}

// TestConnection tests connection with USBridge 2
func (c *USBClient) TestConnection() error {
	return c.TestConnectionWithContext(context.Background())
}

func (c *USBClient) TestConnectionWithContext(ctx context.Context) error {
	_, err := c.makeRequestWithContext(ctx, "GET", "/api/healthz", nil, nil)
	if err == nil {
		logrus.Info("✅ Connected to USBridge 2")
		return nil
	}

	// Compatibility with old server without healthz.
	if IsHTTPNotFound(err) {
		// GetDeviceInfo uses makeRequest, which uses makeRequestWithContext(Background)
		// For consistency, we should probably add context to GetDeviceInfo too,
		// but let's just use makeRequestWithContext directly here for the fallback check.
		_, err := c.makeRequestWithContext(ctx, "GET", "/api/device/info", nil, nil)
		if err == nil {
			logrus.Info("✅ Connected to USBridge 2 (fallback)")
			return nil
		}
		return fmt.Errorf("unable to connect to USBridge 2: %v", err)
	}

	return fmt.Errorf("unable to connect to USBridge 2: %v", err)
}

// GetSnapshots gets snapshots list
func (c *USBClient) GetSnapshots() (*models.SnapshotsResponse, error) {
	resp, err := c.makeRequest("POST", "/api/backup/get_snapshots", []byte("{}"))
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get snapshots: %s", apiResp.Message)
	}

	// Parse data into SnapshotsJSONResponse
	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize data: %v", err)
	}

	var snapshotsJSON models.SnapshotsJSONResponse
	if err := json.Unmarshal(dataBytes, &snapshotsJSON); err != nil {
		return nil, fmt.Errorf("failed to parse snapshots: %v", err)
	}

	// Convert JSON structure to normal structure with correct time
	snapshots := snapshotsJSON.ToSnapshotsResponse()
	return snapshots, nil
}

// GetBaseURL returns USB client base URL
func (c *USBClient) GetBaseURL() string {
	return c.baseURL
}

// DeviceKey names the device for settings kept per device: a hash of its
// master key, the same whichever address (LAN, Tailscale) reached it; the
// host name for a client with no master key (a guest). Not secret.
func (c *USBClient) DeviceKey() string {
	if len(c.apiSecret) > 0 {
		sum := sha256.Sum256(c.apiSecret)
		return hex.EncodeToString(sum[:8])
	}
	if u, err := url.Parse(c.baseURL); err == nil && u.Hostname() != "" {
		return "host-" + u.Hostname()
	}
	return ""
}

// GetPCPanelLeds gets POWER and HDD LEDs state of target computer
func (c *USBClient) GetPCPanelLeds() (*models.PCPanelLedsResponse, error) {
	return c.GetPCPanelLedsWithContext(context.Background())
}

// GetPCPanelLedsWithContext gets POWER and HDD LEDs state with context cancellation.
func (c *USBClient) GetPCPanelLedsWithContext(ctx context.Context) (*models.PCPanelLedsResponse, error) {
	resp, err := c.makeRequestWithContext(ctx, "GET", "/api/pcpanel/leds", nil, nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.PCPanelLedsResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response LEDs: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to read LEDs: %s", apiResp.Message)
	}

	return &apiResp, nil
}

// PressPCPanelButton simulates pressing Power or Reset button on target PC
// durationSec — press duration in seconds (0 = short press, server default).
// Servers that predate duration_ms ignore it and do a short press.
func (c *USBClient) PressPCPanelButton(button string, durationSec int) error {
	if button != "power" && button != "reset" {
		return fmt.Errorf("invalid button: use power or reset")
	}

	if durationSec < 0 {
		durationSec = 0
	}
	req := models.PCPanelButtonRequest{Button: button, DurationMs: durationSec * 1000}
	requestJSON, err := json.Marshal(req)
	if err != nil {
		return fmt.Errorf("failed to serialize request: %v", err)
	}

	resp, err := c.makeRequest("POST", "/api/pcpanel/button", requestJSON)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to press button: %s", apiResp.Message)
	}

	logrus.Infof("✅ PC Panel: button %s pressed (%ds)", button, durationSec)
	return nil
}

// UploadProgressCallback called to update upload progress
type UploadProgressCallback func(percent float64, current, total int64, speed float64, eta time.Duration)

// progressWriter tracks write progress to HTTP connection
type progressWriter struct {
	writer        io.Writer
	total         int64
	current       *int64 // use pointer for atomic operations
	lastLog       time.Time
	lastLogOutput time.Time // when last logged
	startTime     time.Time
	lastCurrent   int64
	callback      UploadProgressCallback
	mu            sync.Mutex
}

func (pw *progressWriter) Write(p []byte) (int, error) {
	n, err := pw.writer.Write(p)
	if n > 0 {
		atomic.AddInt64(pw.current, int64(n))

		// Update progress every 100ms for smooth animation
		pw.mu.Lock()
		now := time.Now()
		shouldUpdate := now.Sub(pw.lastLog) >= 100*time.Millisecond
		pw.mu.Unlock()

		if shouldUpdate {
			current := atomic.LoadInt64(pw.current)
			percent := float64(current) / float64(pw.total) * 100
			if percent > 100 {
				percent = 100
			}

			// Calculate upload speed
			elapsed := now.Sub(pw.startTime).Seconds()
			var speed float64
			if elapsed > 0 {
				speed = float64(current) / elapsed / 1024 / 1024 // MB/s
			}

			// Estimated remaining time
			remaining := pw.total - current
			var eta time.Duration
			if elapsed > 0 && current > 0 && remaining > 0 {
				eta = time.Duration(float64(remaining)/(float64(current)/elapsed)) * time.Second
			}

			// Log progress every second
			pw.mu.Lock()
			shouldLog := now.Sub(pw.lastLogOutput) >= time.Second
			if shouldLog {
				pw.lastLogOutput = now
			}
			pw.lastLog = now
			pw.lastCurrent = current
			pw.mu.Unlock()

			if shouldLog {
				logrus.Infof("📊 Progress: %.1f%% (%.2f MB / %.2f MB) | Speed: %.2f MB/s | Remaining: %v",
					percent,
					float64(current)/1024/1024,
					float64(pw.total)/1024/1024,
					speed,
					eta.Round(time.Second))
			}

			// Call callback to update UI every 100ms
			if pw.callback != nil {
				pw.callback(percent, current, pw.total, speed, eta)
			}
		}
	}

	return n, err
}

// UploadISO uploads ISO image to device
func (c *USBClient) UploadISO(filePath string, fileReader io.Reader) error {
	return c.UploadISOWithProgress(filePath, fileReader, nil)
}

// isRetriableUploadError returns true if upload error can be fixed by retrying.
func isRetriableUploadError(err error) bool {
	if err == nil {
		return false
	}
	s := strings.ToLower(err.Error())
	return strings.Contains(s, "broken pipe") ||
		strings.Contains(s, "connection reset") ||
		strings.Contains(s, "connection refused") ||
		strings.Contains(s, "io: read/write on closed pipe") ||
		strings.Contains(s, "use of closed network connection") ||
		errors.Is(err, io.EOF)
}

func IsConnectionLostError(err error) bool {
	if err == nil {
		return false
	}
	s := strings.ToLower(err.Error())
	return strings.Contains(s, "connection refused") ||
		strings.Contains(s, "connection reset") ||
		strings.Contains(s, "no route to host") ||
		strings.Contains(s, "network is unreachable") ||
		strings.Contains(s, "host is down") ||
		strings.Contains(s, "i/o timeout") ||
		strings.Contains(s, "context deadline exceeded") ||
		strings.Contains(s, "use of closed network connection") ||
		errors.Is(err, io.EOF)
}

// computeMultipartSize computes exact multipart body size via real header generation.
// Uses same multipart.Writer - size is guaranteed to match actual request body.
func computeMultipartSize(boundary, fileName string, fileSize int64) int64 {
	buf := &bytes.Buffer{}
	w := multipart.NewWriter(buf)
	_ = w.SetBoundary(boundary)
	if _, err := w.CreateFormFile("file", fileName); err != nil {
		return 0
	}
	if err := w.Close(); err != nil {
		return 0
	}
	// buf = --{boundary}\r\n + headers + \r\n + \r\n--{boundary}--\r\n (for empty file)
	// With file: same bytes, but instead of empty body - fileSize bytes
	return int64(buf.Len()) + fileSize
}

// UploadISOWithProgress uploads ISO image to device with progress callback.
// Uses streaming - file is not fully loaded into memory, UI does not freeze.
// On broken pipe automatically retries up to 3 times with 3 sec pause.
func (c *USBClient) UploadISOWithProgress(filePath string, fileReader io.Reader, progressCallback UploadProgressCallback) error {
	logrus.Infof("📤 Uploading ISO image to device: %s", filePath)

	// Determine file size for progress bar
	var fileSize int64
	if f, ok := fileReader.(*os.File); ok {
		if info, err := f.Stat(); err == nil {
			fileSize = info.Size()
			logrus.Infof("📊 File size: %.2f MB", float64(fileSize)/1024/1024)
		}
	}

	// Check if retry is possible on error (needs io.Seeker to reset position)
	canRetry := false
	if _, ok := fileReader.(io.Seeker); ok {
		canRetry = true
	}

	const maxRetries = 3
	const retryDelay = 3 * time.Second

	var lastErr error
	for attempt := 0; attempt < maxRetries; attempt++ {
		if attempt > 0 {
			if !canRetry {
				return lastErr
			}
			seeker := fileReader.(io.Seeker)
			if _, err := seeker.Seek(0, 0); err != nil {
				return fmt.Errorf("cannot retry upload: %w", err)
			}
			logrus.Warnf("🔄 Retrying upload (attempt %d/%d) after error: %v", attempt+1, maxRetries, lastErr)
			time.Sleep(retryDelay)
		}

		lastErr = c.doUploadISOAttempt(filePath, fileReader, fileSize, progressCallback)
		if lastErr == nil {
			logrus.Infof("✅ Image successfully uploaded to device")
			return nil
		}
		if !isRetriableUploadError(lastErr) {
			return lastErr
		}
	}
	return lastErr
}

// BaseURL returns the client's base URL (e.g. "https://10.55.0.1:9443").
func (c *USBClient) BaseURL() string {
	return c.baseURL
}

// APIKey returns the client's api key if any.
func (c *USBClient) APIKey() string {
	return c.apiKey
}

// ComputeUploadHMAC computes the HMAC signature for a multipart upload.
func (c *USBClient) ComputeUploadHMAC(endpoint string) (timestamp, signature string) {
	return c.computeUploadHMAC(endpoint)
}

// computeUploadHMAC computes the HMAC signature for a multipart upload.
// Body is excluded from the signature (server skips body for multipart to avoid
// buffering gigabytes into RAM). Timestamp + secret still authenticate the caller.
func (c *USBClient) computeUploadHMAC(endpoint string) (timestamp, signature string) {
	if len(c.apiSecret) == 0 {
		return "", ""
	}
	ts := strconv.FormatInt(time.Now().Unix(), 10)
	sig := CalculateHMACV2("POST", endpoint, ts, "", c.apiSecret)
	return ts, sig
}

// doUploadISOAttempt performs one ISO upload attempt.
func (c *USBClient) doUploadISOAttempt(filePath string, fileReader io.Reader, fileSize int64, progressCallback UploadProgressCallback) error {
	url := c.baseURL + "/api/iso/upload"
	fileName := filepath.Base(filePath)

	if progressCallback != nil && fileSize > 0 {
		progressCallback(0, 0, fileSize, 0, 0)
	}

	pipeReader, pipeWriter := io.Pipe()
	writer := multipart.NewWriter(pipeWriter)
	contentType := writer.FormDataContentType()
	boundary := writer.Boundary()

	uploadTimestamp, uploadSignature := c.computeUploadHMAC("/api/iso/upload")

	var current int64

	go func() {
		defer pipeWriter.Close()
		defer writer.Close()

		part, err := writer.CreateFormFile("file", fileName)
		if err != nil {
			logrus.Errorf("❌ Failed to create form field: %v", err)
			pipeWriter.CloseWithError(err)
			return
		}

		var src io.Reader = fileReader
		if fileSize > 0 && progressCallback != nil {
			src = &progressReader{
				reader:    fileReader,
				total:     fileSize,
				current:   &current,
				startTime: time.Now(),
				lastLog:   time.Now(),
				callback:  progressCallback,
			}
		}

		written, copyErr := io.Copy(part, src)
		if copyErr != nil {
			logrus.Errorf("❌ Failed to read file: %v", copyErr)
			pipeWriter.CloseWithError(copyErr)
			return
		}
		logrus.Infof("📊 Read for sending: %.2f MB", float64(written)/1024/1024)

		if progressCallback != nil {
			total := fileSize
			if total <= 0 {
				total = written
			}
			progressCallback(100, total, total, 0, 0)
		}
	}()

	req, err := http.NewRequest("POST", url, pipeReader)
	if err != nil {
		return fmt.Errorf("failed to create request: %v", err)
	}

	if fileSize > 0 {
		req.ContentLength = computeMultipartSize(boundary, fileName, fileSize)
	}

	req.Header.Set("Content-Type", contentType)
	if fileSize > 0 {
		req.Header.Set("X-File-Size", strconv.FormatInt(fileSize, 10))
	}
	req.Header.Set("Expect", "100-continue")
	if c.guestSigner != nil {
		// A guest signs like every other request, with an empty body (the
		// multipart body is never part of the signature); the server needs the
		// disks capability for the route.
		h, err := c.guestSigner(context.Background(), "POST", "/api/iso/upload", nil)
		if err != nil {
			return fmt.Errorf("guest sign-in: %w", err)
		}
		for k, v := range h {
			req.Header.Set(k, v)
		}
	} else if uploadSignature != "" {
		req.Header.Set("X-Auth-Signature", uploadSignature)
		req.Header.Set("X-Auth-Timestamp", uploadTimestamp)
	} else if c.apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+c.apiKey)
	}

	logrus.Info("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━")
	logrus.Infof("🔍 HTTP REQUEST:")
	logrus.Infof("   Method: %s", req.Method)
	logrus.Infof("   URL: %s", url)
	logrus.Infof("   Headers:")
	for key, values := range req.Header {
		for _, value := range values {
			if key == "Authorization" && value != "" {
				logrus.Infof("     %s: Bearer [HIDDEN]", key)
			} else {
				logrus.Infof("     %s: %s", key, value)
			}
		}
	}
	logrus.Info("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━")

	logrus.Info("⏳ Sending request (streaming mode)...")
	uploadClient := &http.Client{
		Timeout: 3600 * time.Second,
		Transport: &http.Transport{
			Proxy:                 http.ProxyURL(nil),
			ExpectContinueTimeout: 10 * time.Second,
		},
	}
	resp, err := uploadClient.Do(req)
	if err != nil {
		logrus.Errorf("❌ Failed to execute request: %v", err)
		return fmt.Errorf("failed to execute request: %v", err)
	}
	defer resp.Body.Close()

	logrus.Info("✅ Response received")

	respBody, err := io.ReadAll(resp.Body)
	if err != nil {
		logrus.Errorf("❌ Failed to read response: %v", err)
		return fmt.Errorf("failed to read response: %v", err)
	}

	logrus.Info("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━")
	logrus.Infof("🔍 HTTP RESPONSE:")
	logrus.Infof("   Status: %d %s", resp.StatusCode, resp.Status)
	logrus.Infof("   Headers:")
	for key, values := range resp.Header {
		for _, value := range values {
			logrus.Infof("     %s: %s", key, value)
		}
	}
	logrus.Infof("   Response body (%d bytes):", len(respBody))
	if len(respBody) > 0 {
		logrus.Infof("   %s", string(respBody))
	} else {
		logrus.Info("   [empty]")
	}
	logrus.Info("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━")

	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("HTTP error %d: %s", resp.StatusCode, string(respBody))
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(respBody, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to upload image: %s", apiResp.Message)
	}

	return nil
}

// DeleteISO deletes ISO image from device
func (c *USBClient) DeleteISO(filename string) error {
	logrus.Infof("🗑️ Deleting ISO image from device: %s", filename)

	// Prepare request
	request := map[string]string{
		"filename": filename,
	}

	requestJSON, err := json.Marshal(request)
	if err != nil {
		return fmt.Errorf("failed to serialize request: %v", err)
	}

	resp, err := c.makeRequest("POST", "/api/iso/delete", requestJSON)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to delete image: %s", apiResp.Message)
	}

	logrus.Infof("✅ Image successfully deleted from device")
	return nil
}

// GetStorageStatus gets detailed storage status (SD card and eMMC)
func (c *USBClient) GetStorageStatus() (*models.StorageStatusData, error) {
	resp, err := c.makeRequest("GET", "/api/storage/status", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get storage status: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize data: %v", err)
	}

	var storageStatus models.StorageStatusData
	if err := json.Unmarshal(dataBytes, &storageStatus); err != nil {
		return nil, fmt.Errorf("failed to parse storage status: %v", err)
	}

	return &storageStatus, nil
}

// ListScripts lists available Starlark scripts
func (c *USBClient) ListScripts() ([]models.ScriptInfo, error) {
	resp, err := c.makeRequest("GET", "/api/scripts/list", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to list scripts: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to serialize data: %v", err)
	}

	var scripts []models.ScriptInfo
	if err := json.Unmarshal(dataBytes, &scripts); err != nil {
		return nil, fmt.Errorf("failed to parse scripts: %v", err)
	}

	return scripts, nil
}

// RunScript starts a script by path
func (c *USBClient) RunScript(path string) error {
	request := models.ScriptRunRequest{Path: path}
	requestJSON, err := json.Marshal(request)
	if err != nil {
		return fmt.Errorf("failed to serialize request: %v", err)
	}

	resp, err := c.makeRequest("POST", "/api/scripts/run", requestJSON)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to run script: %s", apiResp.Message)
	}

	return nil
}

// GetScriptContent gets raw script content
func (c *USBClient) GetScriptContent(path string) (string, error) {
	endpoint := fmt.Sprintf("/api/scripts/read?path=%s", url.QueryEscape(path))
	resp, err := c.makeRequest("GET", endpoint, nil)
	if err != nil {
		return "", err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return "", fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return "", fmt.Errorf("failed to get script content: %s", apiResp.Message)
	}

	if content, ok := apiResp.Data.(string); ok {
		return content, nil
	}

	// Try to parse from map if it was returned as a structured data
	if dataMap, ok := apiResp.Data.(map[string]interface{}); ok {
		if content, ok := dataMap["content"].(string); ok {
			return content, nil
		}
	}

	return "", fmt.Errorf("invalid script content format")
}

// DeleteScript removes a script by path.
func (c *USBClient) DeleteScript(path string) error {
	request := models.ScriptRunRequest{Path: path}
	requestJSON, err := json.Marshal(request)
	if err != nil {
		return fmt.Errorf("failed to serialize request: %v", err)
	}
	resp, err := c.makeRequest("POST", "/api/scripts/delete", requestJSON)
	if err != nil {
		return err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("failed to delete script: %s", apiResp.Message)
	}
	return nil
}

// StopScript stops a running script
func (c *USBClient) StopScript(path string) error {
	request := models.ScriptRunRequest{Path: path}
	requestJSON, err := json.Marshal(request)
	if err != nil {
		return fmt.Errorf("failed to serialize request: %v", err)
	}

	resp, err := c.makeRequest("POST", "/api/scripts/stop", requestJSON)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to stop script: %s", apiResp.Message)
	}

	return nil
}

// GetScriptStatus returns status of all running/recently finished scripts
func (c *USBClient) GetScriptStatus() ([]models.ScriptRunStatus, error) {
	resp, err := c.makeRequest("GET", "/api/scripts/status", nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get script status: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to re-marshal data: %v", err)
	}

	var statuses []models.ScriptRunStatus
	if err := json.Unmarshal(dataBytes, &statuses); err != nil {
		return nil, fmt.Errorf("failed to parse statuses: %v", err)
	}

	return statuses, nil
}

// GetScriptLog returns print() output lines starting at offset
func (c *USBClient) GetScriptLog(path string, offset int) (*models.ScriptLogResponse, error) {
	endpoint := fmt.Sprintf("/api/scripts/log?path=%s&offset=%d", url.QueryEscape(path), offset)
	resp, err := c.makeRequest("GET", endpoint, nil)
	if err != nil {
		return nil, err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return nil, fmt.Errorf("failed to get script log: %s", apiResp.Message)
	}

	dataBytes, err := json.Marshal(apiResp.Data)
	if err != nil {
		return nil, fmt.Errorf("failed to re-marshal data: %v", err)
	}

	var logResp models.ScriptLogResponse
	if err := json.Unmarshal(dataBytes, &logResp); err != nil {
		return nil, fmt.Errorf("failed to parse log response: %v", err)
	}

	return &logResp, nil
}

// SaveScript saves script content
func (c *USBClient) SaveScript(path, content string) error {
	request := models.ScriptSaveRequest{Path: path, Content: content}
	requestJSON, err := json.Marshal(request)
	if err != nil {
		return fmt.Errorf("failed to serialize request: %v", err)
	}

	resp, err := c.makeRequest("POST", "/api/scripts/write", requestJSON)
	if err != nil {
		return err
	}

	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}

	if !apiResp.Success {
		return fmt.Errorf("failed to save script: %s", apiResp.Message)
	}

	return nil
}

func (c *USBClient) AddVirtualDisplay(width, height, fps int, primary, exclusive bool) (*models.APIResponse, error) {
	payload := map[string]any{
		"width":     width,
		"height":    height,
		"fps":       fps,
		"primary":   primary,
		"exclusive": exclusive,
	}
	bodyBytes, err := json.Marshal(payload)
	if err != nil {
		return nil, err
	}
	resp, err := c.makeRequest("POST", "/api/video/virtual_displays", bodyBytes)
	if err != nil {
		return nil, err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return nil, fmt.Errorf("API error: %s", apiResp.Message)
	}
	return &apiResp, nil
}

// SetVirtualDisplayPrimary turns "the virtual display is the primary
// display" on or off; the agent applies it to the live virtual display right
// away.
func (c *USBClient) SetVirtualDisplayPrimary(id string, primary bool) error {
	body, err := json.Marshal(map[string]bool{"primary": primary})
	if err != nil {
		return err
	}
	resp, err := c.makeRequest("POST", "/api/video/virtual_displays/"+url.PathEscape(id)+"/primary", body)
	if err != nil {
		return err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("API error: %s", apiResp.Message)
	}
	return nil
}

// SetMonitorEnabled switches one of the agent's monitors (physical or
// virtual) on or off, like Windows' "Disconnect this display". The agent
// refuses to switch off its only active display.
func (c *USBClient) SetMonitorEnabled(monitorID string, enabled bool) error {
	body, err := json.Marshal(map[string]any{"monitor_id": monitorID, "enabled": enabled})
	if err != nil {
		return err
	}
	resp, err := c.makeRequest("POST", "/api/video/monitors/enabled", body)
	if err != nil {
		return err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("API error: %s", apiResp.Message)
	}
	return nil
}

// SetMonitorPrimary makes one of the agent's active Windows monitors the
// primary display (taskbar and new windows open there).
func (c *USBClient) SetMonitorPrimary(monitorID string) error {
	body, err := json.Marshal(map[string]any{"monitor_id": monitorID})
	if err != nil {
		return err
	}
	resp, err := c.makeRequest("POST", "/api/video/monitors/primary", body)
	if err != nil {
		return err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return fmt.Errorf("API error: %s", apiResp.Message)
	}
	return nil
}

func (c *USBClient) RemoveVirtualDisplay(id string) (*models.APIResponse, error) {
	resp, err := c.makeRequest("DELETE", "/api/video/virtual_displays/"+url.PathEscape(id), nil)
	if err != nil {
		return nil, err
	}
	var apiResp models.APIResponse
	if err := json.Unmarshal(resp, &apiResp); err != nil {
		return nil, fmt.Errorf("failed to parse response: %v", err)
	}
	if !apiResp.Success {
		return nil, fmt.Errorf("API error: %s", apiResp.Message)
	}
	return &apiResp, nil
}
