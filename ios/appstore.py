# /// script
# requires-python = ">=3.12"
# dependencies = ["pyjwt==2.10.1", "cryptography==50.0.2"]
# ///
"""The App Store listing and submission of the iPhone app (P5D.17), through the App Store
Connect API with the owner's key, never the Apple ID signed in to Xcode (CONTRIBUTING.md).

    uv run ios/appstore.py status            what App Store Connect has for the version being prepared
    uv run ios/appstore.py version 1.0.1     make (or rename) the version being prepared
    uv run ios/appstore.py listing           send ios/AppStore/metadata (and what's new) to it
    uv run ios/appstore.py screenshots       upload ios/AppStore/screenshots, replacing the version's
    uv run ios/appstore.py build 9           attach build 9 once App Store Connect has processed it
    uv run ios/appstore.py submit            submit the version to App Review

The key is RIVERMIND_ASC_KEY_ID and RIVERMIND_ASC_ISSUER, its .p8 in
~/.appstoreconnect/private_keys/, as for `ios/release.sh upload`. The privacy label (App Privacy)
is not in the API: the owner answers it on the website once (docs/ios.md has the answers). The
App Review contact (a name, a phone number and an email Apple may call about the review) is the
owner's and never in the repository: `listing` reads it from CONTACT, a JSON object with
firstName, lastName, phone ("+1 …") and email, and `status` says whether Apple still lacks it.
"""

import hashlib
import json
import os
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

import jwt

APP = "6840760635"  # RiverMind Poker: Hold’em, com.rivermindpoker.app
API = "https://api.appstoreconnect.apple.com"
HERE = Path(__file__).resolve().parent
METADATA = HERE / "AppStore" / "metadata"
SCREENSHOTS = HERE / "AppStore" / "screenshots" / "en-US"
# The 6.9-inch iPhone's 1320 × 2868 and the 13-inch iPad's 2064 × 2752 (ios/screenshots.sh).
DISPLAYS = {"APP_IPHONE_67": SCREENSHOTS, "APP_IPAD_PRO_3GEN_129": SCREENSHOTS / "ipad"}
CONTACT = Path.home() / ".config" / "rivermind-poker" / "review-contact.json"
EDITABLE = {"PREPARE_FOR_SUBMISSION", "DEVELOPER_REJECTED", "REJECTED", "METADATA_REJECTED"}


def token() -> str:
    key_id = os.environ.get("RIVERMIND_ASC_KEY_ID")
    issuer = os.environ.get("RIVERMIND_ASC_ISSUER")
    if not key_id or not issuer:
        sys.exit("Set RIVERMIND_ASC_KEY_ID and RIVERMIND_ASC_ISSUER (CONTRIBUTING.md)")
    key = (Path.home() / ".appstoreconnect" / "private_keys" / f"AuthKey_{key_id}.p8").read_text()
    now = int(time.time())
    claims = {"iss": issuer, "iat": now, "exp": now + 1100, "aud": "appstoreconnect-v1"}
    return jwt.encode(claims, key, algorithm="ES256", headers={"kid": key_id, "typ": "JWT"})


def call(method: str, path: str, body: dict | None = None) -> dict:
    url = path if path.startswith("https://") else API + path
    data = json.dumps(body).encode() if body is not None else None
    headers = {"Authorization": f"Bearer {token()}", "Content-Type": "application/json"}
    request = urllib.request.Request(url, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(request) as response:
            text = response.read()
    except urllib.error.HTTPError as error:
        sys.exit(f"{method} {path}: {error.code} {error.read().decode()[:20000]}")
    return json.loads(text) if text else {}


def every(path: str) -> list[dict]:
    items, url = [], path
    while url:
        page = call("GET", url)
        items += page["data"]
        url = page.get("links", {}).get("next")
    return items


def text(*parts: str) -> str | None:
    path = METADATA.joinpath(*parts)
    return path.read_text().strip() if path.exists() else None


def version() -> dict:
    """The version being prepared: the one App Store Connect lets us edit."""
    versions = call("GET", f"/v1/apps/{APP}/appStoreVersions?filter[platform]=IOS&limit=10")["data"]
    editable = [v for v in versions if v["attributes"]["appStoreState"] in EDITABLE]
    if not editable:
        sys.exit("No version is being prepared: make one with `version X.Y.Z`")
    return editable[0]


def localization(version_id: str) -> dict:
    found = call("GET", f"/v1/appStoreVersions/{version_id}/appStoreVersionLocalizations")["data"]
    return next(item for item in found if item["attributes"]["locale"] == "en-US")


def app_info() -> dict:
    infos = call("GET", f"/v1/apps/{APP}/appInfos")["data"]
    return next(i for i in infos if i["attributes"]["state"] != "READY_FOR_DISTRIBUTION") if len(infos) > 1 else infos[0]


def status() -> None:
    v = version()
    attributes = v["attributes"]
    print(f"version {attributes['versionString']}: {attributes['appStoreState']}, released {attributes['releaseType']}")
    build = call("GET", f"/v1/appStoreVersions/{v['id']}/build")["data"]
    print("build:", build["attributes"]["version"] if build else "none attached")
    loc = localization(v["id"])["attributes"]
    print("listing:", "complete" if all(loc.get(k) for k in ("description", "keywords", "supportUrl")) else "incomplete")
    for display in DISPLAYS:
        sets = call("GET", f"/v1/appStoreVersionLocalizations/{localization(v['id'])['id']}/appScreenshotSets")["data"]
        ids = [s["id"] for s in sets if s["attributes"]["screenshotDisplayType"] == display]
        shots = every(f"/v1/appScreenshotSets/{ids[0]}/appScreenshots") if ids else []
        states = sorted({s["attributes"]["assetDeliveryState"]["state"] for s in shots})
        print(f"screenshots {display}: {len(shots)} {states}")
    detail = call("GET", f"/v1/appStoreVersions/{v['id']}/appStoreReviewDetail").get("data")
    contact = detail and all(detail["attributes"].get(k) for k in ("contactFirstName", "contactLastName", "contactPhone", "contactEmail"))
    print("App Review contact:", "set" if contact else f"MISSING (the owner's, in {CONTACT}, then `listing`)")
    off = [
        t["relationships"]["territory"]["data"]["id"]
        for t in every(f"/v2/appAvailabilities/{APP}/territoryAvailabilities?limit=200&include=territory")
        if not t["attributes"]["available"]
    ]
    print("not available in:", ", ".join(off) or "nowhere left out (France should be: Q-19)")
    print("App Privacy: not in the API; the owner answers it on the website (docs/ios.md)")
    rating = call("GET", f"/v1/appInfos/{app_info()['id']}/ageRatingDeclaration")["data"]["attributes"]
    print("simulated gambling:", rating.get("gamblingSimulated"), "· voice (messaging):", rating.get("messagingAndChat"))


def make_version(number: str) -> None:
    versions = call("GET", f"/v1/apps/{APP}/appStoreVersions?filter[platform]=IOS&limit=10")["data"]
    editable = [v for v in versions if v["attributes"]["appStoreState"] in EDITABLE]
    if editable:
        v = editable[0]
        call("PATCH", f"/v1/appStoreVersions/{v['id']}", {"data": {"type": "appStoreVersions", "id": v["id"], "attributes": {"versionString": number}}})
    else:
        call("POST", "/v1/appStoreVersions", {"data": {
            "type": "appStoreVersions",
            "attributes": {"platform": "IOS", "versionString": number, "releaseType": "AFTER_APPROVAL"},
            "relationships": {"app": {"data": {"type": "apps", "id": APP}}},
        }})
    print("preparing", number)


def listing() -> None:
    v = version()
    loc = localization(v["id"])
    attributes = {
        "description": text("en-US", "description.txt"),
        "keywords": text("en-US", "keywords.txt"),
        "marketingUrl": text("en-US", "marketing_url.txt"),
        "promotionalText": text("en-US", "promotional_text.txt"),
        "supportUrl": text("en-US", "support_url.txt"),
    }
    # What's new is refused on a first release and wanted on every later one.
    released = any(
        x["attributes"]["appStoreState"] == "READY_FOR_SALE"
        for x in call("GET", f"/v1/apps/{APP}/appStoreVersions?limit=10")["data"]
    )
    if released:
        attributes["whatsNew"] = text("en-US", "release_notes.txt")
    call("PATCH", f"/v1/appStoreVersionLocalizations/{loc['id']}", {"data": {"type": "appStoreVersionLocalizations", "id": loc["id"], "attributes": attributes}})
    info = app_info()
    info_loc = next(i for i in call("GET", f"/v1/appInfos/{info['id']}/appInfoLocalizations")["data"] if i["attributes"]["locale"] == "en-US")
    call("PATCH", f"/v1/appInfoLocalizations/{info_loc['id']}", {"data": {"type": "appInfoLocalizations", "id": info_loc["id"], "attributes": {
        "subtitle": text("en-US", "subtitle.txt"), "privacyPolicyUrl": text("en-US", "privacy_url.txt")}}})
    review = {"notes": text("review", "notes.txt"), "demoAccountRequired": False}
    if CONTACT.exists():
        contact = json.loads(CONTACT.read_text())
        review |= {f"contact{k[0].upper()}{k[1:]}": contact[k] for k in ("firstName", "lastName", "phone", "email")}
    detail = call("GET", f"/v1/appStoreVersions/{v['id']}/appStoreReviewDetail").get("data")
    if not detail:
        call("POST", "/v1/appStoreReviewDetails", {"data": {
            "type": "appStoreReviewDetails",
            "attributes": review,
            "relationships": {"appStoreVersion": {"data": {"type": "appStoreVersions", "id": v["id"]}}},
        }})
    elif CONTACT.exists() or detail["attributes"].get("contactPhone"):
        # Apple refuses a change to the review details that leaves the contact empty.
        call("PATCH", f"/v1/appStoreReviewDetails/{detail['id']}", {"data": {"type": "appStoreReviewDetails", "id": detail["id"], "attributes": review}})
    else:
        print(f"review notes not sent: Apple wants the App Review contact first ({CONTACT})")
    print("listing sent for", v["attributes"]["versionString"])


def screenshots() -> None:
    loc = localization(version()["id"])
    sets = {s["attributes"]["screenshotDisplayType"]: s["id"] for s in call("GET", f"/v1/appStoreVersionLocalizations/{loc['id']}/appScreenshotSets")["data"]}
    for display, folder in DISPLAYS.items():
        if display in sets:
            for old in every(f"/v1/appScreenshotSets/{sets[display]}/appScreenshots"):
                call("DELETE", f"/v1/appScreenshots/{old['id']}")
            set_id = sets[display]
        else:
            set_id = call("POST", "/v1/appScreenshotSets", {"data": {
                "type": "appScreenshotSets",
                "attributes": {"screenshotDisplayType": display},
                "relationships": {"appStoreVersionLocalization": {"data": {"type": "appStoreVersionLocalizations", "id": loc["id"]}}},
            }})["data"]["id"]
        for path in sorted(folder.glob("*.png")):
            data = path.read_bytes()
            shot = call("POST", "/v1/appScreenshots", {"data": {
                "type": "appScreenshots",
                "attributes": {"fileName": path.name, "fileSize": len(data)},
                "relationships": {"appScreenshotSet": {"data": {"type": "appScreenshotSets", "id": set_id}}},
            }})["data"]
            for op in shot["attributes"]["uploadOperations"]:
                part = data[op["offset"] : op["offset"] + op["length"]]
                headers = {h["name"]: h["value"] for h in op["requestHeaders"]}
                urllib.request.urlopen(urllib.request.Request(op["url"], data=part, method=op["method"], headers=headers)).read()
            call("PATCH", f"/v1/appScreenshots/{shot['id']}", {"data": {"type": "appScreenshots", "id": shot["id"], "attributes": {
                "uploaded": True, "sourceFileChecksum": hashlib.md5(data).hexdigest()}}})
            print("uploaded", display, path.name)


def attach(number: str) -> None:
    v = version()
    builds = call("GET", f"/v1/builds?filter[app]={APP}&filter[version]={number}&include=preReleaseVersion")["data"]
    if not builds:
        sys.exit(f"App Store Connect has no build {number} yet")
    build = builds[0]
    if build["attributes"]["processingState"] != "VALID":
        sys.exit(f"build {number} is {build['attributes']['processingState']}: wait for VALID")
    call("PATCH", f"/v1/appStoreVersions/{v['id']}/relationships/build", {"data": {"type": "builds", "id": build["id"]}})
    print(f"build {number} attached to {v['attributes']['versionString']}")


def submit() -> None:
    v = version()
    open_ones = call("GET", f"/v1/reviewSubmissions?filter[app]={APP}&filter[platform]=IOS&filter[state]=READY_FOR_REVIEW")["data"]
    submission = open_ones[0] if open_ones else call("POST", "/v1/reviewSubmissions", {"data": {
        "type": "reviewSubmissions",
        "attributes": {"platform": "IOS"},
        "relationships": {"app": {"data": {"type": "apps", "id": APP}}},
    }})["data"]
    items = call("GET", f"/v1/reviewSubmissions/{submission['id']}/items")["data"]
    if not items:
        call("POST", "/v1/reviewSubmissionItems", {"data": {
            "type": "reviewSubmissionItems",
            "relationships": {
                "reviewSubmission": {"data": {"type": "reviewSubmissions", "id": submission["id"]}},
                "appStoreVersion": {"data": {"type": "appStoreVersions", "id": v["id"]}},
            },
        }})
    done = call("PATCH", f"/v1/reviewSubmissions/{submission['id']}", {"data": {"type": "reviewSubmissions", "id": submission["id"], "attributes": {"submitted": True}}})
    print(f"{v['attributes']['versionString']} submitted: {done['data']['attributes']['state']}")


if __name__ == "__main__":
    args = sys.argv[1:]
    commands = {"status": status, "listing": listing, "screenshots": screenshots, "submit": submit}
    if len(args) == 1 and args[0] in commands:
        commands[args[0]]()
    elif len(args) == 2 and args[0] == "version":
        make_version(args[1])
    elif len(args) == 2 and args[0] == "build":
        attach(args[1])
    else:
        sys.exit(__doc__)
