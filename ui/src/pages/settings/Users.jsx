import { Fragment, useCallback, useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { useAuthState } from "../../common/useAuthContext";
import { logout } from "../../common/actions";
import Icon from "../../ui/Icon";
import Menu from "../../ui/Menu";
import { Dialog, confirm } from "../../ui/Dialog";
import { toast, reason } from "../../ui/toast";

function UserDialog({ user, isMe, onClose, onSaved }) {
  const { dispatch } = useAuthState();
  const editing = !!user;
  const [form, setForm] = useState({ userid: user?.userid || "", email: user?.email || "", newPassword: "" });
  const [error, setError] = useState("");
  const set = (e) => setForm({ ...form, [e.target.name]: e.target.value });
  const save = async () => {
    if (!form.userid.trim()) return setError("Enter a user name.");
    if (!editing && !form.newPassword) return setError("Enter a password for the new user.");
    const renamed = editing && form.userid.trim() !== user.userid;
    if (renamed && !await confirm({
      title: `Rename ${user.userid} to ${form.userid.trim()}?`,
      text: isMe
        ? "You are signed out and sign in with the new name. Your documents and paired tablets stay as they are."
        : "They sign in with the new name from now on. Their documents and paired tablets stay as they are.",
      action: isMe ? "Rename and sign out" : "Rename user",
    })) return;
    try {
      if (editing) await apiService.updateuser({ userid: user.userid, newUserId: renamed ? form.userid.trim() : undefined, email: form.email, newPassword: form.newPassword });
      else await apiService.createuser(form);
      toast.success(editing ? `Saved ${form.userid}` : `Added ${form.userid}`);
      if (renamed && isMe) return logout(dispatch);
      onSaved();
    } catch (e) {
      setError(reason(e));
    }
  };
  return (
    <Dialog title={editing ? `Edit ${user.userid}` : "Add a user"} onClose={onClose} onSubmit={save}
      footer={<>
        <button type="button" className="btn" onClick={onClose}>Cancel</button>
        <button type="submit" className="btn primary">{editing ? "Save changes" : "Add user"}</button>
      </>}>
      {error && <div className="notice error" role="alert">{error}</div>}
      <label className="field">
        <span>User name</span>
        <input type="text" name="userid" value={form.userid} onChange={set} autoFocus={!editing} autoComplete="off" />
        {editing && <small>{isMe ? "This is the name you sign in with." : "This is the name they sign in with."}</small>}
      </label>
      <label className="field">
        <span>Email</span>
        <input type="text" inputMode="email" name="email" value={form.email} onChange={set} autoComplete="off" />
        <small>Used as the sender when this person emails documents from the tablet.</small>
      </label>
      <label className="field">
        <span>{editing ? "New password" : "Password"}</span>
        <input type="password" name="newPassword" value={form.newPassword} onChange={set} autoComplete="new-password" />
        {editing && <small>Leave empty to keep the current password.</small>}
      </label>
    </Dialog>
  );
}

// An address written out whole: where it does not fit on one line it breaks after the @ or before a dot, never in the
// middle of a word.
function Email({ address }) {
  if (!address) return null;
  return address.split(/(?=\.)|(?<=@)/).map((part, i) => <Fragment key={i}>{i > 0 && <wbr />}<span>{part}</span></Fragment>);
}

export function Users() {
  const { state: { user: me } } = useAuthState();
  const [users, setUsers] = useState(null);
  const [dialog, setDialog] = useState(null);
  const load = useCallback(() => {
    apiService.getJson("users").then(setUsers).catch((e) => toast.error(`Could not load the users: ${reason(e)}`));
  }, []);
  useEffect(load, [load]);

  const setAdmin = async (u, make) => {
    const q = make
      ? { title: `Make ${u.userid} an admin?`, text: "Admins can add and remove users and read the server log.", action: "Make admin" }
      : { title: `Remove the admin role from ${u.userid}?`, action: "Remove admin role" };
    if (!await confirm(q)) return;
    // the email travels along because the server keeps the fields it is sent
    apiService.updateuser({ userid: u.userid, email: u.email, isAdmin: make })
      .catch((e) => toast.error(`Could not change the role: ${reason(e)}`))
      .finally(load);
  };
  const remove = async (u) => {
    if (!await confirm({ title: `Delete ${u.userid}?`, text: "The account and all its documents on this server are deleted. This can not be undone.", action: "Delete user", danger: true })) return;
    apiService.deleteuser(u.userid)
      .then(() => toast.success(`Deleted ${u.userid}`))
      .catch((e) => toast.error(`Could not delete ${u.userid}: ${reason(e)}`))
      .finally(load);
  };

  return (
    <>
      <div className="actions" style={{ justifyContent: "flex-end", margin: "0.75rem 0" }}>
        <button className="btn primary" onClick={() => setDialog({})}><Icon name="plus" />Add user</button>
      </div>
      {users && (
        <table className="ruled users">
          <thead><tr><th>User</th><th className="hide-small">Email</th><th>Role</th><th className="hide-small">Added</th><th /></tr></thead>
          <tbody>
            {users.map((u) => (
              <tr key={u.userid}>
                <td><span className="name-cell"><Icon name="user" /><span>{u.userid}{u.email && <span className="email-under"><Email address={u.email} /></span>}</span></span></td>
                <td className="hide-small cell-email"><Email address={u.email} /></td>
                <td className="num">{u.isAdmin ? "Admin" : "User"}</td>
                <td className="num hide-small">{u.CreatedAt && !u.CreatedAt.startsWith("0001") ? new Date(u.CreatedAt).toLocaleDateString() : ""}</td>
                <td className="tight">
                  <Menu label={`Actions for ${u.userid}`} button={<Icon name="more" />} items={[
                    { label: "Edit", onClick: () => setDialog({ user: u }) },
                    u.userid !== me.UserID && (u.isAdmin
                      ? { label: "Remove admin role", onClick: () => setAdmin(u, false) }
                      : { label: "Make admin", onClick: () => setAdmin(u, true) }),
                    u.userid !== me.UserID && "-",
                    u.userid !== me.UserID && { label: "Delete user", danger: true, onClick: () => remove(u) },
                  ]} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {dialog && <UserDialog user={dialog.user} isMe={dialog.user?.userid === me.UserID} onClose={() => setDialog(null)} onSaved={() => { setDialog(null); load(); }} />}
    </>
  );
}
