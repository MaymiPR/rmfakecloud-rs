import { useEffect, useState } from "react";
import { Redirect, useHistory, useLocation } from "react-router-dom";
import { useAuthState } from "../common/useAuthContext";
import { loginUser } from "../common/actions";
import apiService from "../services/api.service";
import Logo from "../ui/Logo";
import { Button, Field } from "../ui/kit";

// account names keep letters, digits and . @ - _ (as the server saves them): "Admin Test" becomes AdminTest
const savedName = (name) => name.replace(/[^a-zA-Z0-9.@-_]/g, "");

export default function Login() {
  const history = useHistory();
  const location = useLocation();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [address, setAddress] = useState("");
  const [code, setCode] = useState("");
  // a server with no account yet asks for the first one, which administers it
  const [creating, setCreating] = useState(false);
  const { state: { user, errorMessage, loading }, dispatch } = useAuthState();

  useEffect(() => {
    let live = true;
    apiService.setup().then((s) => live && setCreating(!!s.needs_account));
    return () => { live = false; };
  }, []);

  if (user) return <Redirect to="/documents" />;

  const mismatch = creating && again !== "" && again !== password;
  const ready = username && password && (!creating || (again === password && code.trim()));

  const submit = async (e) => {
    e.preventDefault();
    if (!ready) return;
    await loginUser(dispatch, creating ? { email: username, password, address: address.trim(), setup_code: code.trim() } : { email: username, password });
    if (localStorage.getItem("currentUser")) {
      history.push(location.state?.from?.pathname || "/documents");
    } else {
      // someone else made the first account meanwhile: this is a sign-in page again
      apiService.setup().then((s) => setCreating(!!s.needs_account));
    }
  };

  const wrong = !!errorMessage && !creating;
  const refused = !!errorMessage && creating;
  return (
    <main className="login si" id="main">
      <div className="si-card">
        <div className="si-brand"><Logo size={28} />rmfakecloud-rs</div>
        <h1>{creating ? "Make the first account" : "Sign in"}</h1>
        <p className="k-lead muted">{creating ? "It is the admin: it adds the other people and looks after the server." : "To your tablets, documents and connections."}</p>
        <form onSubmit={submit}>
          {creating && (
            <Field label="Setup code" id="setup-code" value={code} autoComplete="off" spellCheck="false" disabled={loading} mono
              onChange={(e) => setCode(e.target.value)}
              error={refused ? "The account could not be made. Check the setup code and try again." : undefined}
              help={<>The server prints it in its log when it starts with no accounts, for example: <code>docker compose logs rmfakecloud | grep "setup code"</code>. It stops working once this account exists.</>} />
          )}
          <Field label="User name" id="username" value={username} autoFocus autoComplete="username" disabled={loading}
            onChange={(e) => setUsername(e.target.value)}
            help={creating && username && savedName(username) !== username
              ? <>Your account name will be <strong>{savedName(username)}</strong>: names keep only letters, digits and . @ - _</>
              : undefined} />
          {creating && (
            <Field label="Email" id="address" type="email" value={address} autoComplete="email" disabled={loading}
              onChange={(e) => setAddress(e.target.value)}
              help="Optional. The reMarkable shows it as your account and sends your documents by email from it; without one, your user name stands in." />
          )}
          <Field label="Password" id="password" type="password" value={password} autoComplete={creating ? "new-password" : "current-password"} disabled={loading}
            onChange={(e) => setPassword(e.target.value)}
            error={wrong ? "That user name and password do not match. Check Caps Lock." : undefined} />
          {creating && (
            <Field label="Password again" id="password-again" type="password" value={again} autoComplete="new-password" disabled={loading}
              onChange={(e) => setAgain(e.target.value)} error={mismatch ? "The passwords are not the same." : undefined} />
          )}
          <Button type="submit" variant="primary" className="wide" disabled={loading || !ready} aria-busy={loading || undefined}>
            {creating ? (loading ? "Making the account" : "Make the account") : (loading ? "Signing in" : "Sign in")}
          </Button>
        </form>
        {!creating && <p className="si-alt">Forgot it? An admin can set a new one under Settings, Users.</p>}
      </div>
    </main>
  );
}
