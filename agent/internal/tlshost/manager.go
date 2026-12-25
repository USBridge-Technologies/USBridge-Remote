// Package tlshost owns the two cert/key pairs the agent's HTTPS listener
// (see internal/app's tlsServer, cfg.TLSPort) can present:
//   - the Tailscale-issued cert for this node's own <node>.<tailnet>.ts.net
//     name, trusted by any browser on the tailnet.
//   - a self-signed cert for everything else (LAN and tailnet IPs), which a
//     browser must be told to accept once.
//
// Mirrors usbridge_service/web/tls_manager.go's design (same self-signed
// generation shape, same SNI-based GetCertificate dispatch) but built fresh
// for this repo rather than shared code -- see this repo and that one's own
// READMEs for why they're separate products with no shared Go module.
package tlshost

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"fmt"
	"log"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// goneFiles: what older versions kept for a <label>.device.usbridge.io name.
var goneFiles = []string{"device-cert.pem", "device-key.pem", "device-hostname.txt", "device-demand.txt"}

const (
	selfCertFile = "self-cert.pem"
	selfKeyFile  = "self-key.pem"
	// Self-signed cert validity -- long-lived since renewing it invalidates
	// every browser's TOFU exception for this machine, forcing the "not
	// private" warning to reappear.
	selfSignedValidity = 5 * 365 * 24 * time.Hour
)

// Manager is safe for concurrent use -- GetCertificate runs on every TLS
// handshake, potentially concurrently, while EnsureSelfSigned/
// InstallTailnetCert run from a single background watchdog goroutine but
// must never race a handshake reading the fields they update.
type Manager struct {
	mu       sync.Mutex
	dir      string // persistence directory, e.g. <StateDir>/web-tls
	self     *tls.Certificate
	selfLeaf *x509.Certificate

	// tailnet/tailnetLeaf/tailnetHostname: the Tailscale-issued cert for
	// this node's own MagicDNS name (<node>.<tailnet>.ts.net, see
	// tailscale.Service.CertPair) -- what a browser on the same tailnet gets.
	// Not persisted: tsnet keeps the pair in its own state dir.
	tailnet         *tls.Certificate
	tailnetLeaf     *x509.Certificate
	tailnetHostname string

	// tailnetHTTPSOff/tailnetHTTPSURL: Tailscale is signed in but its
	// tailnet has HTTPS certificates off (see SetTailnetHTTPSOff).
	tailnetHTTPSOff bool
	tailnetHTTPSURL string
}

// NewManager returns a Manager persisting its certs under dir (created on
// first write if missing) -- typically filepath.Join(cfg.StateDir,
// "web-tls").
func NewManager(dir string) *Manager {
	return &Manager{dir: dir}
}

// LoadPersisted reads back whatever cert pairs were saved on a previous
// run, so a restart doesn't throw away a self-signed cert a browser
// already has a TOFU exception for.
func (m *Manager) LoadPersisted() {
	m.mu.Lock()
	defer m.mu.Unlock()
	if cert, leaf, err := loadCertKeyPairFiles(filepath.Join(m.dir, selfCertFile), filepath.Join(m.dir, selfKeyFile)); err == nil {
		m.self, m.selfLeaf = cert, leaf
	}
	for _, f := range goneFiles {
		_ = os.Remove(filepath.Join(m.dir, f))
	}
}

// EnsureSelfSigned (re)generates and persists the self-signed cert if none
// exists yet, or if the existing one no longer covers every ip in `ips`
// (e.g. a fresh DHCP lease) or is expiring soon. Cheap to call on every
// listener-refresh tick when unchanged -- a single in-memory coverage
// check, no disk I/O.
func (m *Manager) EnsureSelfSigned(ips []net.IP, dnsNames []string) error {
	m.mu.Lock()
	defer m.mu.Unlock()

	if m.selfLeaf != nil && certCoversIPs(m.selfLeaf, ips) && certCoversDNSNames(m.selfLeaf, dnsNames) && !certExpiringSoon(m.selfLeaf, time.Now(), 30*24*time.Hour) {
		return nil
	}

	if err := os.MkdirAll(m.dir, 0700); err != nil {
		return fmt.Errorf("tlshost: create %s: %w", m.dir, err)
	}
	certPEM, keyPEM, err := generateSelfSignedCertificate(ips, dnsNames)
	if err != nil {
		return fmt.Errorf("tlshost: generate self-signed cert: %w", err)
	}
	cert, leaf, err := parseCertKeyPair(certPEM, keyPEM)
	if err != nil {
		return fmt.Errorf("tlshost: parse generated self-signed cert: %w", err)
	}
	if err := os.WriteFile(filepath.Join(m.dir, selfCertFile), certPEM, 0644); err != nil {
		log.Printf("tlshost: failed to persist self-signed cert: %v", err)
	}
	if err := os.WriteFile(filepath.Join(m.dir, selfKeyFile), keyPEM, 0600); err != nil {
		log.Printf("tlshost: failed to persist self-signed key: %v", err)
	}
	m.self, m.selfLeaf = cert, leaf
	log.Printf("🔒 [tls] self-signed cert ready (ips=%v dns=%v, valid until %s)", ips, dnsNames, leaf.NotAfter.Format(time.RFC3339))
	return nil
}

// InstallTailnetCert installs the Tailscale-issued pair for hostname (see
// the tailnet field doc comment). Idempotent: an unchanged pair is a no-op.
func (m *Manager) InstallTailnetCert(hostname string, certPEM, keyPEM []byte) error {
	cert, leaf, err := parseCertKeyPair(certPEM, keyPEM)
	if err != nil {
		return fmt.Errorf("tlshost: parse tailnet cert: %w", err)
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.tailnetLeaf != nil && m.tailnetHostname == hostname && m.tailnetLeaf.Equal(leaf) {
		return nil
	}
	m.tailnet, m.tailnetLeaf, m.tailnetHostname = cert, leaf, hostname
	log.Printf("🔒 [tls] tailnet cert ready for %s (valid until %s)", hostname, leaf.NotAfter.Format(time.RFC3339))
	return nil
}

func (m *Manager) SetTailnetHTTPSOff(off bool, url string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if !off {
		url = ""
	}
	m.tailnetHTTPSOff, m.tailnetHTTPSURL = off, url
}

// ClearTailnetCert drops the tailnet cert (Tailscale signed out, or HTTPS
// certificates turned off for the tailnet).
func (m *Manager) ClearTailnetCert() {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.tailnet != nil {
		log.Printf("🔒 [tls] tailnet cert for %s dropped", m.tailnetHostname)
	}
	m.tailnet, m.tailnetLeaf, m.tailnetHostname = nil, nil, ""
}

// TailnetHostname is the MagicDNS name a valid tailnet cert is installed
// for, "" without one (or once it expired).
func (m *Manager) TailnetHostname() string {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.tailnetLeaf == nil || time.Now().After(m.tailnetLeaf.NotAfter) {
		return ""
	}
	return m.tailnetHostname
}

// CertStatus is a snapshot of what GetCertificate is currently serving --
// what the agent's Status UI (and any thin client reading it over adminapi)
// shows, so the user doesn't have to inspect the browser's own padlock.
type CertStatus struct {
	// ExpiresAt is the NotAfter of the tailnet cert if there is one, of the
	// self-signed one otherwise, zero before either.
	ExpiresAt time.Time `json:"expiresAt"`
	// TailnetHostname is this node's <node>.<tailnet>.ts.net name while a
	// Tailscale-issued cert for it is served (see InstallTailnetCert).
	TailnetHostname string `json:"tailnetHostname,omitempty"`
	// TailnetHTTPSOff: Tailscale is signed in, but HTTPS certificates are
	// off for its tailnet, so there is no TailnetHostname cert.
	// TailnetHTTPSEnableURL is the Tailscale page an admin turns them on
	// at, "" when Tailscale offered none (then: admin console, DNS page).
	TailnetHTTPSOff       bool   `json:"tailnetHttpsOff,omitempty"`
	TailnetHTTPSEnableURL string `json:"tailnetHttpsEnableUrl,omitempty"`
}

// CertStatus reports what GetCertificate is currently serving -- cheap,
// in-memory only, safe to call from a UI refresh tick.
func (m *Manager) CertStatus() CertStatus {
	m.mu.Lock()
	defer m.mu.Unlock()
	tailnetHost := ""
	if m.tailnetLeaf != nil && time.Now().Before(m.tailnetLeaf.NotAfter) {
		tailnetHost = m.tailnetHostname
	}
	httpsOff := m.tailnetHTTPSOff && tailnetHost == ""
	httpsURL := ""
	if httpsOff {
		httpsURL = m.tailnetHTTPSURL
	}
	st := CertStatus{TailnetHostname: tailnetHost, TailnetHTTPSOff: httpsOff, TailnetHTTPSEnableURL: httpsURL}
	if tailnetHost != "" {
		st.ExpiresAt = m.tailnetLeaf.NotAfter
	} else if m.selfLeaf != nil {
		st.ExpiresAt = m.selfLeaf.NotAfter
	}
	return st
}

// GetCertificate is a tls.Config.GetCertificate callback: picks the tailnet
// cert when the client's SNI name matches the hostname it was issued for,
// the self-signed cert otherwise (including when no SNI name was sent at
// all, e.g. a bare-IP connection).
func (m *Manager) GetCertificate(hello *tls.ClientHelloInfo) (*tls.Certificate, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if hello.ServerName != "" && m.tailnet != nil && hostnamesEqual(hello.ServerName, m.tailnetHostname) {
		return m.tailnet, nil
	}
	if m.self != nil {
		return m.self, nil
	}
	return nil, fmt.Errorf("tlshost: no certificate available yet")
}

func hostnamesEqual(a, b string) bool {
	norm := func(s string) string { return strings.TrimSuffix(strings.ToLower(strings.TrimSpace(s)), ".") }
	a, b = norm(a), norm(b)
	return a != "" && a == b
}

// --- pure, unit-testable helpers ---

func certCoversIPs(leaf *x509.Certificate, ips []net.IP) bool {
	for _, want := range ips {
		found := false
		for _, have := range leaf.IPAddresses {
			if have.Equal(want) {
				found = true
				break
			}
		}
		if !found {
			return false
		}
	}
	return true
}

func certCoversDNSNames(leaf *x509.Certificate, names []string) bool {
	have := make(map[string]bool, len(leaf.DNSNames))
	for _, n := range leaf.DNSNames {
		have[strings.ToLower(n)] = true
	}
	for _, want := range names {
		if !have[strings.ToLower(want)] {
			return false
		}
	}
	return true
}

func certExpiringSoon(leaf *x509.Certificate, now time.Time, within time.Duration) bool {
	return leaf.NotAfter.IsZero() || now.Add(within).After(leaf.NotAfter)
}

func generateSelfSignedCertificate(ips []net.IP, dnsNames []string) (certPEM, keyPEM []byte, err error) {
	priv, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generate key: %w", err)
	}
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 128))
	if err != nil {
		return nil, nil, fmt.Errorf("generate serial: %w", err)
	}
	template := x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: "usbridge-agent", Organization: []string{"USBridge"}},
		NotBefore:             time.Now().Add(-time.Hour),
		NotAfter:              time.Now().Add(selfSignedValidity),
		KeyUsage:              x509.KeyUsageDigitalSignature | x509.KeyUsageCertSign,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
		BasicConstraintsValid: true,
		IsCA:                  true, // self-signed leaf acting as its own issuer
		IPAddresses:           ips,
		DNSNames:              dnsNames,
	}
	der, err := x509.CreateCertificate(rand.Reader, &template, &template, &priv.PublicKey, priv)
	if err != nil {
		return nil, nil, fmt.Errorf("create certificate: %w", err)
	}
	keyDER, err := x509.MarshalPKCS8PrivateKey(priv)
	if err != nil {
		return nil, nil, fmt.Errorf("marshal key: %w", err)
	}
	certPEM = pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der})
	keyPEM = pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: keyDER})
	return certPEM, keyPEM, nil
}

func parseCertKeyPair(certPEM, keyPEM []byte) (*tls.Certificate, *x509.Certificate, error) {
	cert, err := tls.X509KeyPair(certPEM, keyPEM)
	if err != nil {
		return nil, nil, err
	}
	leaf, err := x509.ParseCertificate(cert.Certificate[0])
	if err != nil {
		return nil, nil, err
	}
	return &cert, leaf, nil
}

func loadCertKeyPairFiles(certPath, keyPath string) (*tls.Certificate, *x509.Certificate, error) {
	certPEM, err := os.ReadFile(certPath)
	if err != nil {
		return nil, nil, err
	}
	keyPEM, err := os.ReadFile(keyPath)
	if err != nil {
		return nil, nil, err
	}
	return parseCertKeyPair(certPEM, keyPEM)
}
