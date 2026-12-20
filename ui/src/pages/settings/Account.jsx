// Settings > Your account (docs/design/spec.html, Settings): change the password, sign out.
import { useState } from "react";
import apiService from "../../services/api.service";
import { useAuthState } from "../../common/useAuthContext";
import { logout } from "../../common/actions";
import { confirm } from "../../ui/Dialog";
import { BackLink, Button, Field, Group, Label, PageHead, Row } from "../../ui/kit";

export default function Account() {
  const { state: { user }, dispatch } = useAuthState();
  const [form, setForm] = useState({ userid: user.UserID, currentPassword: "", newPassword: "", confirmNewPassword: "" });
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const set = (e) => { setForm({ ...form, [e.target.name]: e.target.value }); setError(""); };
  const differ = form.confirmNewPassword !== "" && form.newPassword !== form.confirmNewPassword;

  const submit = async (e) => {
    e.preventDefault();
    if (form.newPassword !== form.confirmNewPassword) return setError("The two new passwords are not the same.");
    setSaving(true);
    try {
      const r = await apiService.resetPassword(form);
      if (r.ok) return logout(dispatch); // signing in again with the new password proves it works
      const body = await r.json().catch(() => ({}));
      setError(body.error || `The password was not changed (the server answered ${r.status}).`);
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  };
  const signOut = async () => {
    if (await confirm({ title: "Sign out of rmfakecloud-rs?", action: "Sign out" })) logout(dispatch);
  };

  return (
    <div className="page narrow">
      <BackLink to="/settings">Settings</BackLink>
      <PageHead title="Your account" lead={`Signed in as ${user.UserID}${user.scopes === "sync15" ? ", using the current sync protocol." : "."}`} />
      <Label>Change password</Label>
      <form className="k-group account-password" onSubmit={submit}>
        <Field label="Current password" type="password" name="currentPassword" value={form.currentPassword} onChange={set} autoComplete="current-password" />
        <Field label="New password" type="password" name="newPassword" value={form.newPassword} onChange={set} autoComplete="new-password" />
        <Field label="New password again" type="password" name="confirmNewPassword" value={form.confirmNewPassword} onChange={set} autoComplete="new-password"
          error={differ ? "The two new passwords are not the same." : error || undefined}
          help="You are signed out afterwards and sign in with the new password. Paired tablets stay paired." />
        <Button type="submit" variant="primary" disabled={saving || !form.currentPassword || !form.newPassword || differ}>Change password</Button>
      </form>
      <Group>
        <Row title="Sign out" sub="On this browser." keep><Button small onClick={signOut}>Sign out</Button></Row>
      </Group>
    </div>
  );
}
