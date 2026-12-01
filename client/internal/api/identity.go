package api

import (
	"encoding/json"

	"usbridge-client/internal/models"
)

// The monitor and USB device the KVM shows the PC (usbridge
// web/identity_api.go). Older firmware has neither: the calls fail and the
// client shows no picker.

// edidEndpoint: async=1 tells the KVM this client follows a capture-card
// write (writing/progress) and keeps the user from unplugging the card;
// without it the KVM doesn't offer capture-card writes at all.
const edidEndpoint = "/api/device/edid?async=1"

func (c *USBClient) GetEDID() (*models.EDIDStatus, error) {
	var s models.EDIDStatus
	resp, err := c.makeRequest("GET", edidEndpoint, nil)
	if err := apiData(resp, err, "EDID", &s); err != nil {
		return nil, err
	}
	return &s, nil
}

// SetEDID writes a preset into the KVM's HDMI chip; the PC sees it once the
// KVM is power cycled.
func (c *USBClient) SetEDID(id string) (*models.EDIDStatus, error) {
	return c.SetEDIDWithOptions(id, false)
}

// SetEDIDWithOptions writes a preset into the KVM's HDMI chip; on MS2130,
// highRefresh injects MS2130-safe 1080p@120Hz + 720p@120/240Hz timings.
func (c *USBClient) SetEDIDWithOptions(id string, highRefresh bool) (*models.EDIDStatus, error) {
	payload := map[string]any{"id": id}
	if highRefresh {
		payload["high_refresh"] = true
	}
	body, _ := json.Marshal(payload)
	var s models.EDIDStatus
	resp, err := c.makeRequest("POST", edidEndpoint, body)
	if err := apiData(resp, err, "EDID", &s); err != nil {
		return nil, err
	}
	return &s, nil
}

func (c *USBClient) GetUSBIdentity() (*models.USBIdentityStatus, error) {
	var s models.USBIdentityStatus
	resp, err := c.makeRequest("GET", "/api/device/usb_identity", nil)
	if err := apiData(resp, err, "USB identity", &s); err != nil {
		return nil, err
	}
	return &s, nil
}

// SetUSBIdentity saves the identities ("" = USBridge's own) on the KVM,
// which rebuilds its USB devices with them.
func (c *USBClient) SetUSBIdentity(kbm, audio string) (*models.USBIdentityStatus, error) {
	return c.SetUSBIdentityWithProfile(kbm, audio, "")
}

// SetUSBIdentityWithProfile saves the USB identities and active device profile
// on the KVM so the selected profile survives reboots and syncs across clients.
func (c *USBClient) SetUSBIdentityWithProfile(kbm, audio, profile string) (*models.USBIdentityStatus, error) {
	payload := map[string]string{"kbm": kbm, "audio": audio}
	if profile != "" {
		payload["profile"] = profile
	}
	body, _ := json.Marshal(payload)
	var s models.USBIdentityStatus
	resp, err := c.makeRequest("POST", "/api/device/usb_identity", body)
	if err := apiData(resp, err, "USB identity", &s); err != nil {
		return nil, err
	}
	return &s, nil
}
