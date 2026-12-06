package forkrelease

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"sync"
	"sync/atomic"
	"time"
)

// The release channel (Config.StreamerChannel): by default the repo's latest release,
// which GitHub never makes a pre-release. On the test channel the newest published
// release with pre-releases counted -- the same rule the app's own Test update channel
// follows.
var testChannel atomic.Bool

// releasesURL lists the repo's releases newest first; a variable for tests.
var releasesURL = "https://api.github.com/repos/" + repo + "/releases?per_page=30"

// releaseDownloadPrefix is where a release's assets live, given its tag; a variable for tests.
var releaseDownloadPrefix = "https://github.com/" + repo + "/releases/download/"

// A resolved test release stays in use for a while: the manifest, its signature and the
// archive must all come from the one release even if another is published in between.
const testBaseTTL = 2 * time.Minute

var (
	baseMu     sync.Mutex
	baseCached string
	baseAt     time.Time
)

// SetTestChannel selects the test channel.
func SetTestChannel(on bool) {
	testChannel.Store(on)
	baseMu.Lock()
	baseCached, baseAt = "", time.Time{}
	baseMu.Unlock()
}

// TestChannel reports whether the test channel is selected.
func TestChannel() bool { return testChannel.Load() }

// base is the download prefix of the release to use now.
func base(ctx context.Context) (string, error) {
	if !testChannel.Load() {
		return baseURL, nil
	}
	baseMu.Lock()
	defer baseMu.Unlock()
	if baseCached != "" && time.Since(baseAt) < testBaseTTL {
		return baseCached, nil
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, releasesURL, nil)
	if err != nil {
		return "", err
	}
	req.Header.Set("User-Agent", "usbridge-agent-forkrelease")
	req.Header.Set("Accept", "application/vnd.github+json")
	resp, err := httpClient.Do(req)
	if err != nil {
		return "", fmt.Errorf("list releases: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("list releases: HTTP %d", resp.StatusCode)
	}
	var releases []struct {
		Tag   string `json:"tag_name"`
		Draft bool   `json:"draft"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(nil, resp.Body, 4<<20)).Decode(&releases); err != nil {
		return "", fmt.Errorf("list releases: %w", err)
	}
	for _, r := range releases {
		if r.Draft || r.Tag == "" {
			continue
		}
		baseCached, baseAt = releaseDownloadPrefix+r.Tag+"/", time.Now()
		return baseCached, nil
	}
	return "", fmt.Errorf("list releases: no published release")
}
