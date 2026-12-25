package tlshost

import (
	"crypto/tls"
	"crypto/x509"
	"net"
	"os"
	"path/filepath"
	"testing"
)

func TestEnsureSelfSigned_GeneratesAndCovers(t *testing.T) {
	m := NewManager(t.TempDir())
	ip := net.ParseIP("127.0.0.1")
	if err := m.EnsureSelfSigned([]net.IP{ip}, []string{"usbridge-agent.local"}); err != nil {
		t.Fatalf("EnsureSelfSigned: %v", err)
	}
	cert, err := m.GetCertificate(&tls.ClientHelloInfo{})
	if err != nil {
		t.Fatalf("GetCertificate: %v", err)
	}
	if cert == nil {
		t.Fatal("GetCertificate returned nil cert with no error")
	}
}

func TestEnsureSelfSigned_NoOpWhenAlreadyCovers(t *testing.T) {
	m := NewManager(t.TempDir())
	ip := net.ParseIP("127.0.0.1")
	if err := m.EnsureSelfSigned([]net.IP{ip}, nil); err != nil {
		t.Fatal(err)
	}
	first := m.selfLeaf
	if err := m.EnsureSelfSigned([]net.IP{ip}, nil); err != nil {
		t.Fatal(err)
	}
	if m.selfLeaf != first {
		t.Error("EnsureSelfSigned regenerated the cert even though it already covered the requested IPs")
	}
}

func TestEnsureSelfSigned_RegeneratesWhenIPMissing(t *testing.T) {
	m := NewManager(t.TempDir())
	if err := m.EnsureSelfSigned([]net.IP{net.ParseIP("127.0.0.1")}, nil); err != nil {
		t.Fatal(err)
	}
	first := m.selfLeaf
	if err := m.EnsureSelfSigned([]net.IP{net.ParseIP("127.0.0.1"), net.ParseIP("192.168.1.5")}, nil); err != nil {
		t.Fatal(err)
	}
	if m.selfLeaf == first {
		t.Error("EnsureSelfSigned did not regenerate when a new IP needed covering")
	}
	if !certCoversIPs(m.selfLeaf, []net.IP{net.ParseIP("192.168.1.5")}) {
		t.Error("regenerated cert still doesn't cover the new IP")
	}
}

func TestLoadPersisted_RoundTripsSelfSignedAcrossInstances(t *testing.T) {
	dir := t.TempDir()
	m1 := NewManager(dir)
	if err := m1.EnsureSelfSigned([]net.IP{net.ParseIP("127.0.0.1")}, nil); err != nil {
		t.Fatal(err)
	}

	m2 := NewManager(dir)
	m2.LoadPersisted()
	if m2.selfLeaf == nil {
		t.Fatal("LoadPersisted did not pick up the previously generated self-signed cert")
	}
	if m2.selfLeaf.SerialNumber.Cmp(m1.selfLeaf.SerialNumber) != 0 {
		t.Error("loaded cert has a different serial than what was persisted -- not actually the same cert")
	}
}

func TestGetCertificate_ErrorsWhenNothingInstalledYet(t *testing.T) {
	m := NewManager(t.TempDir())
	if _, err := m.GetCertificate(&tls.ClientHelloInfo{}); err == nil {
		t.Fatal("expected an error before EnsureSelfSigned/InstallDeviceCert has ever run")
	}
}

func TestInstallTailnetCert_GetCertificatePicksItBySNI(t *testing.T) {
	m := NewManager(t.TempDir())
	if err := m.EnsureSelfSigned([]net.IP{net.ParseIP("127.0.0.1")}, nil); err != nil {
		t.Fatal(err)
	}
	certPEM, keyPEM, err := generateSelfSignedCertificate(nil, []string{"pc.tail1234.ts.net"})
	if err != nil {
		t.Fatal(err)
	}
	if err := m.InstallTailnetCert("pc.tail1234.ts.net", certPEM, keyPEM); err != nil {
		t.Fatalf("InstallTailnetCert: %v", err)
	}
	if got := m.TailnetHostname(); got != "pc.tail1234.ts.net" {
		t.Errorf("TailnetHostname = %q", got)
	}
	got, err := m.GetCertificate(&tls.ClientHelloInfo{ServerName: "PC.tail1234.ts.net."})
	if err != nil {
		t.Fatal(err)
	}
	leaf, _ := x509.ParseCertificate(got.Certificate[0])
	if len(leaf.DNSNames) != 1 || leaf.DNSNames[0] != "pc.tail1234.ts.net" {
		t.Errorf("SNI ts.net got cert for %v, want the tailnet cert", leaf.DNSNames)
	}
	other, _ := m.GetCertificate(&tls.ClientHelloInfo{ServerName: "other.example"})
	if other == got {
		t.Error("another SNI name must get the self-signed cert, not the tailnet one")
	}
	if st := m.CertStatus(); st.TailnetHostname != "pc.tail1234.ts.net" {
		t.Errorf("CertStatus.TailnetHostname = %q", st.TailnetHostname)
	}
	m.ClearTailnetCert()
	if m.TailnetHostname() != "" {
		t.Error("TailnetHostname should be empty after ClearTailnetCert")
	}
}

// Files of a name older versions had are removed, the self-signed pair stays.
func TestLoadPersisted_RemovesFilesOfDeviceNames(t *testing.T) {
	dir := t.TempDir()
	if err := NewManager(dir).EnsureSelfSigned([]net.IP{net.ParseIP("127.0.0.1")}, nil); err != nil {
		t.Fatal(err)
	}
	for _, f := range goneFiles {
		if err := os.WriteFile(filepath.Join(dir, f), []byte("x"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	NewManager(dir).LoadPersisted()
	left, err := os.ReadDir(dir)
	if err != nil {
		t.Fatal(err)
	}
	if len(left) != 2 || left[0].Name() != selfCertFile || left[1].Name() != selfKeyFile {
		t.Errorf("left = %v, want the self-signed pair only", left)
	}
}
