// Settings: people, the server and your own account, each a folder row, and the look of this site in this browser
// (docs/design/spec.html, Settings).
import { useEffect, useState } from "react";
import { useAuthState } from "../../common/useAuthContext";
import apiService from "../../services/api.service";
import { useTheme } from "../../ui/theme";
import { Group, Label, PageHead, Row, Select, Tag } from "../../ui/kit";

const LOOKS = [{ value: "auto", label: "Same as this device" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }];
const LOOK_ICON = { auto: "auto", light: "sun", dark: "moon" };

export default function Settings() {
  const { state: { user } } = useAuthState();
  const admin = !!user && !!user.Roles && user.Roles[0] === "Admin";
  const [theme, setTheme] = useTheme();
  // a newer release for the server: a tag on its row (the phone's bar has no room to say it)
  const [update, setUpdate] = useState(null);
  useEffect(() => {
    if (admin) apiService.updates().then((r) => setUpdate(r.available || null)).catch(() => {});
  }, [admin]);
  return (
    <div className="page narrow">
      <PageHead title="Settings" />
      {admin && <Label>Server</Label>}
      {admin && (
        <Group>
          <Row icon="users" title="Users" to="/settings/users" />
          <Row icon="gear" title="Server" meta={update ? <Tag kind="accent">Update</Tag> : null} to="/settings/server" />
          <Row icon="font" title="Drawing pages" to="/settings/drawing" />
        </Group>
      )}
      <Label>You</Label>
      <Group>
        <Row icon="user" title="Your account" to="/settings/account" />
        <Row icon="tablet" title="Devices and apps" to="/settings/devices" />
        <Row icon={LOOK_ICON[theme]} title="Look" keep><Select label="Look" value={theme} options={LOOKS} onChange={setTheme} /></Row>
      </Group>
    </div>
  );
}
