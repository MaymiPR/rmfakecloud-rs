// Settings: people, the server and your own account, each a folder row, and the look of this site in this browser
// (docs/design/spec.html, Settings).
import { useAuthState } from "../../common/useAuthContext";
import { useTheme } from "../../ui/theme";
import { Group, Label, PageHead, Row, Select } from "../../ui/kit";

const LOOKS = [{ value: "auto", label: "Same as this device" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }];
const LOOK_ICON = { auto: "auto", light: "sun", dark: "moon" };

export default function Settings() {
  const { state: { user } } = useAuthState();
  const admin = !!user && !!user.Roles && user.Roles[0] === "Admin";
  const [theme, setTheme] = useTheme();
  return (
    <div className="page narrow">
      <PageHead title="Settings" lead={admin ? "People, this server and your own account." : "Your account and your devices."} />
      {admin && <Label>Server</Label>}
      {admin && (
        <Group>
          <Row icon="users" title="Users" sub="Each person's documents and tablets" to="/settings/users" />
          <Row icon="gear" title="Server" sub="Its version, its updates and its log" to="/settings/server" />
          <Row icon="font" title="Drawing pages" sub="Fonts and templates, so PDFs look as on the tablet" to="/settings/drawing" />
        </Group>
      )}
      <Label>You</Label>
      <Group>
        <Row icon="user" title="Your account" sub="Password, sign out" to="/settings/account" />
        <Row icon="tablet" title="Devices and apps" sub="Tablets and apps paired with your account, and adding one" to="/settings/devices" />
        <Row icon={LOOK_ICON[theme]} title="Look" sub="Light or dark, in this browser" keep><Select label="Look" value={theme} options={LOOKS} onChange={setTheme} /></Row>
      </Group>
    </div>
  );
}
