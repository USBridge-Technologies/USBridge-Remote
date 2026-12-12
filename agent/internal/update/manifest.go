// Package update implements USBridge Agent's self-update mechanism for
// Windows, Linux, and macOS (the only platforms the agent ships for).
//
// TODO(rustshine): this only covers the open-source Sunshine-based agent
// build that's actually published via GitHub Releases today (see the
// bundled sunshine/Sunshine.app in scripts/build_macos.sh and
// internal/streamhost/sunshine_*.go). A closed-source "Rustshine"
// streaming-host variant is not yet published on GitHub, so it has no
// release channel for this package to check against — revisit this file
// once that build gets its own distribution/signing pipeline instead of
// assuming it can reuse this one as-is.
//
// The update channel is signature-gated end to end so it stays safe even if
// the transport itself is compromised (a MITM proxy, a poisoned DNS answer,
// a compromised CDN edge in front of GitHub, ...):
//
//  1. CI (scripts/sign_update_manifest.go) builds manifest-agent.json
//     listing every platform artifact's exact SHA-256, then signs those
//     exact bytes with an Ed25519 private key that only exists as a GitHub
//     Actions secret.
//  2. This package fetches manifest-agent.json + manifest-agent.json.sig
//     from the latest stable GitHub Release and verifies the signature
//     against the public key compiled into this binary (pubkey.go) before
//     trusting a single byte of it.
//  3. Only once that signature checks out does the SHA-256 it names for
//     this platform get used to validate the downloaded update artifact.
//
// A network attacker who can intercept the download can at best serve
// stale bytes (which fail their own recorded hash) or an entirely
// unrelated file (same); they cannot make this binary accept anything that
// wasn't produced by whoever holds the private key, because nothing here
// is trusted until step 2 passes.
package update

import (
	"context"
	"crypto/ed25519"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"sort"
	"strconv"
	"strings"
)

// manifestMaxBytes bounds how much of the manifest/signature responses we'll
// read, so a malicious or misbehaving server can't OOM us before signature
// verification even happens.
const manifestMaxBytes = 1 << 20 // 1 MiB

// releaseListMaxBytes caps the GitHub releases listing, which carries every
// asset of every release (~90 KB each) and so overflowed manifestMaxBytes,
// truncating the JSON ("unexpected end of JSON input").
const releaseListMaxBytes = 8 << 20

// PlatformAsset is one platform's entry in the signed manifest.
type PlatformAsset struct {
	Asset  string `json:"asset"`
	SHA256 string `json:"sha256"`
}

// Manifest is the signed, versioned update descriptor CI publishes.
type Manifest struct {
	App       string                   `json:"app"`
	Version   string                   `json:"version"`
	Platforms map[string]PlatformAsset `json:"platforms"`

	// Tag is the GitHub release this manifest was fetched from; empty means
	// /releases/latest. Not part of the signed bytes.
	Tag string `json:"-"`
}

// releaseAssetURL points at a fixed, version-independent asset name under
// the repo's /releases/latest — GitHub resolves this to whichever release
// currently has make_latest set, i.e. the newest stable (non-prerelease)
// build. Test/prerelease builds (release-all-test.yml's "test-*" tags)
// never set make_latest, so they're structurally invisible here — the
// update channel only ever sees stable releases.
func releaseAssetURL(name string) string {
	return assetURL("", name)
}

// assetURL is releaseAssetURL for a specific release tag ("" = latest).
func assetURL(tag, name string) string {
	if tag == "" {
		return fmt.Sprintf("https://github.com/%s/%s/releases/latest/download/%s", repoOwner, repoName, name)
	}
	return fmt.Sprintf("https://github.com/%s/%s/releases/download/%s/%s", repoOwner, repoName, tag, name)
}

// latestTestTag finds the newest published release, pre-release or not --
// by the version in its tag, not the API's order: GitHub doesn't list newest
// first (release-v3.2.19 came before 3.2.20 and 3.2.21, and the Test channel
// then said "no updates"). A pre-release may carry any tag — the
// release-all "prerelease" box keeps release-v<ver>, release-all-test.yml
// prefixes test- — and a stable release newer than every pre-release is
// what the Test channel should be on too. Only picks which release to
// read; the manifest signature is still what gates trust.
func latestTestTag(ctx context.Context, client *http.Client) (string, error) {
	api := fmt.Sprintf("https://api.github.com/repos/%s/%s/releases?per_page=15", repoOwner, repoName)
	body, err := fetchBytesMax(ctx, client, api, releaseListMaxBytes)
	if err != nil {
		// The unauthenticated API allows 60 requests an hour per IP (403
		// beyond that); the releases feed has no such limit.
		tags, ferr := listTagsFromFeed(ctx, client)
		if ferr != nil {
			return "", fmt.Errorf("list releases: %w", err)
		}
		return newestReleaseTag(tags)
	}
	var releases []struct {
		Tag   string `json:"tag_name"`
		Draft bool   `json:"draft"`
	}
	if err := json.Unmarshal(body, &releases); err != nil {
		return "", fmt.Errorf("parse releases: %w", err)
	}
	var tags []string
	for _, r := range releases {
		if !r.Draft {
			tags = append(tags, r.Tag)
		}
	}
	return newestReleaseTag(tags)
}

var feedTagRE = regexp.MustCompile(`/releases/tag/([^"'<>\s]+)`)

// listTagsFromFeed reads release tags (drafts excluded, newest first) from
// the repo's public releases.atom feed, which github.com serves without the
// API's per-IP rate limit.
func listTagsFromFeed(ctx context.Context, client *http.Client) ([]string, error) {
	u := fmt.Sprintf("https://github.com/%s/%s/releases.atom", repoOwner, repoName)
	body, err := fetchBytesMax(ctx, client, u, releaseListMaxBytes)
	if err != nil {
		return nil, err
	}
	var tags []string
	seen := map[string]bool{}
	for _, m := range feedTagRE.FindAllStringSubmatch(string(body), -1) {
		t, err := url.PathUnescape(m[1])
		if err != nil || seen[t] {
			continue
		}
		seen[t] = true
		tags = append(tags, t)
	}
	if len(tags) == 0 {
		return nil, fmt.Errorf("no releases in feed")
	}
	return tags, nil
}

func isDateVersion(v string) bool {
	head, _, _ := strings.Cut(v, ".")
	if len(head) == 4 && head[0] == '2' && head[1] == '0' {
		return true
	}
	return false
}

// newestReleaseTag picks the tag with the highest version (release-v3.2.21,
// test-3.2.21-...). Legacy date-stamped tags (e.g. test-2026.12.06) are only
// considered when no semver tag is present, so they never outrank 3.x.y.
func newestReleaseTag(tags []string) (string, error) {
	hasSemver := false
	for _, t := range tags {
		if v := tagVersion(t); v != "" && !isDateVersion(v) {
			hasSemver = true
			break
		}
	}
	best, bestVer := "", ""
	for _, t := range tags {
		v := tagVersion(t)
		if v == "" || (hasSemver && isDateVersion(v)) {
			continue
		}
		if best == "" || isNewerVersion(v, bestVer) {
			best, bestVer = t, v
		}
	}
	if best != "" {
		return best, nil
	}
	if len(tags) > 0 {
		return tags[0], nil
	}
	return "", fmt.Errorf("no release published")
}

// tagVersion is the first dotted number in tag ("release-v3.2.21" ->
// "3.2.21"), "" when there is none.
func tagVersion(tag string) string {
	start := -1
	for i := 0; i <= len(tag); i++ {
		digit := i < len(tag) && tag[i] >= '0' && tag[i] <= '9'
		dot := i < len(tag) && tag[i] == '.' && start >= 0
		if start < 0 && digit {
			start = i
		}
		if start >= 0 && !digit && !dot {
			v := strings.TrimRight(tag[start:i], ".")
			if strings.Contains(v, ".") {
				return v
			}
			start = -1
		}
	}
	return ""
}

// ReleaseEntry describes one published GitHub release available for manual
// version selection (including rollback to an older signed release).
type ReleaseEntry struct {
	Version    string
	Tag        string
	Prerelease bool
}

// listReleaseEntries returns recent non-draft releases from GitHub sorted
// newest-first. When includePrerelease is false, pre-releases are skipped.
func listReleaseEntries(ctx context.Context, client *http.Client, includePrerelease bool) ([]ReleaseEntry, error) {
	api := fmt.Sprintf("https://api.github.com/repos/%s/%s/releases?per_page=25", repoOwner, repoName)
	type listedRelease struct {
		Tag        string `json:"tag_name"`
		Draft      bool   `json:"draft"`
		Prerelease bool   `json:"prerelease"`
	}
	var releases []listedRelease
	body, err := fetchBytesMax(ctx, client, api, releaseListMaxBytes)
	if err != nil {
		tags, ferr := listTagsFromFeed(ctx, client)
		if ferr != nil {
			return nil, fmt.Errorf("list releases: %w", err)
		}
		// The feed doesn't say which releases are pre-releases; the test
		// workflow's tag prefix does.
		for _, t := range tags {
			releases = append(releases, listedRelease{Tag: t, Prerelease: strings.HasPrefix(t, "test-")})
		}
	} else if err := json.Unmarshal(body, &releases); err != nil {
		return nil, fmt.Errorf("parse releases: %w", err)
	}
	seen := make(map[string]struct{}, len(releases))
	out := make([]ReleaseEntry, 0, len(releases))
	for _, r := range releases {
		if r.Draft || r.Tag == "" {
			continue
		}
		if !includePrerelease && r.Prerelease {
			continue
		}
		ver := tagVersion(r.Tag)
		if ver == "" {
			continue
		}
		if _, dup := seen[r.Tag]; dup {
			continue
		}
		seen[r.Tag] = struct{}{}
		out = append(out, ReleaseEntry{
			Version:    ver,
			Tag:        r.Tag,
			Prerelease: r.Prerelease,
		})
	}
	sort.SliceStable(out, func(i, j int) bool {
		if out[i].Version != out[j].Version {
			return isNewerVersion(out[i].Version, out[j].Version)
		}
		return !out[i].Prerelease && out[j].Prerelease
	})
	if len(out) > 15 {
		out = out[:15]
	}
	return out, nil
}

// fetchManifest downloads and signature-verifies this app's update
// manifest. It returns an error for any transport problem, a bad
// signature, or a manifest whose "app" field doesn't match this binary —
// callers must treat all of those as "no update available right now"
// rather than surfacing them as fatal.
func fetchManifest(ctx context.Context, client *http.Client) (*Manifest, error) {
	tag := ""
	if GetChannel() == ChannelTest {
		var err error
		if tag, err = latestTestTag(ctx, client); err != nil {
			return nil, err
		}
	}
	return fetchManifestForTag(ctx, client, tag)
}

func fetchManifestForTag(ctx context.Context, client *http.Client, tag string) (*Manifest, error) {
	manifestName := "manifest-" + appName + ".json"
	body, err := fetchBytes(ctx, client, assetURL(tag, manifestName))
	if err != nil {
		return nil, fmt.Errorf("fetch manifest: %w", err)
	}
	sigText, err := fetchBytes(ctx, client, assetURL(tag, manifestName+".sig"))
	if err != nil {
		return nil, fmt.Errorf("fetch manifest signature: %w", err)
	}
	sig, err := base64.StdEncoding.DecodeString(strings.TrimSpace(string(sigText)))
	if err != nil {
		return nil, fmt.Errorf("decode manifest signature: %w", err)
	}

	if !ed25519.Verify(publicKey, body, sig) {
		return nil, fmt.Errorf("manifest signature verification failed — refusing to trust it")
	}

	var m Manifest
	if err := json.Unmarshal(body, &m); err != nil {
		return nil, fmt.Errorf("parse manifest: %w", err)
	}
	if m.App != appName {
		return nil, fmt.Errorf("manifest is for app %q, expected %q", m.App, appName)
	}
	m.Tag = tag
	return &m, nil
}

func fetchBytes(ctx context.Context, client *http.Client, url string) ([]byte, error) {
	return fetchBytesMax(ctx, client, url, manifestMaxBytes)
}

func fetchBytesMax(ctx context.Context, client *http.Client, url string, max int64) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "USBridge-"+appName+"-updater")
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("unexpected status %d for %s", resp.StatusCode, url)
	}
	return io.ReadAll(io.LimitReader(resp.Body, max))
}

// isNewerVersion reports whether remote is a strictly newer dotted version
// than local (e.g. "2.1.9" > "2.1.8"). Both are expected to be plain
// numeric dotted versions — that's the only format ./VERSION / -ldflags
// -X main.version ever produce in this repo, so no pre-release/build-
// metadata suffix handling is needed. Missing/non-numeric components
// compare as 0, and a shorter version is padded with zeros.
func isNewerVersion(remote, local string) bool {
	r, l := splitVersion(remote), splitVersion(local)
	n := len(r)
	if len(l) > n {
		n = len(l)
	}
	for i := 0; i < n; i++ {
		var rv, lv int
		if i < len(r) {
			rv = r[i]
		}
		if i < len(l) {
			lv = l[i]
		}
		if rv != lv {
			return rv > lv
		}
	}
	return false
}

func splitVersion(v string) []int {
	v = strings.TrimPrefix(strings.TrimSpace(v), "v")
	parts := strings.Split(v, ".")
	out := make([]int, len(parts))
	for i, p := range parts {
		// A non-numeric component (shouldn't happen for this repo's
		// versioning) just contributes 0 rather than aborting the compare.
		n, _ := strconv.Atoi(strings.TrimSpace(p))
		out[i] = n
	}
	return out
}

// sortedPlatformKeys is only used for logging (deterministic output),
// never for anything security-relevant.
func sortedPlatformKeys(m map[string]PlatformAsset) []string {
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}
