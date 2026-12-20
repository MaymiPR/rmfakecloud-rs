import { useEffect } from "react";
import { BrowserRouter as Router, Link, Redirect, Route, Switch } from "react-router-dom";
import { Empty, Group } from "./ui/kit";

import apiService from "./services/api.service";
import { AuthProvider, useAuthState } from "./common/useAuthContext";
import Role from "./common/Role";
import Shell from "./ui/Shell";
import LiveEvents from "./ui/live";
import { Toasts } from "./ui/toast";
import { ConfirmHost } from "./ui/Dialog";

import Login from "./pages/Login";
import Documents from "./pages/Documents";
import Archive from "./pages/Archive";
import Activity from "./pages/Activity";
import Devices from "./pages/settings/Devices";
import Integrations from "./pages/connections/Connections";
import Obsidian from "./pages/connections/Obsidian";
import Paprika from "./pages/connections/Paprika";
import TabletMods from "./pages/tablet/TabletMods";
import Account from "./pages/settings/Account";
import Server from "./pages/settings/Server";
import UsersPage from "./pages/settings/UsersPage";
import Drawing from "./pages/settings/Drawing";
import ScreenShare from "./pages/ScreenShare";
import Design from "./pages/Design";
import Settings from "./pages/settings/Settings";
import Glance from "./pages/tablet/Glance";
import { AddTabletPage } from "./pages/tablet/AddTablet";
import { DeviceMoved, ModsMoved, Moved, ToTablet } from "./routes";

// Pages for signed-in people; `roles` narrows a page to admins.
// `bare`: the page is the whole screen, without the top bar (Glance)
function Private({ component: Component, roles, bare, ...rest }) {
  const { state: { user } } = useAuthState();
  return (
    <Route {...rest} render={(props) => {
      if (!user) return <Redirect to={{ pathname: "/login", state: { from: props.location } }} />;
      // a page for admins, opened by someone else: it says so, and the person stays signed in
      if (roles && user.Roles && roles.indexOf(user.Roles[0]) === -1) return <Shell><NotAllowed /></Shell>;
      return bare ? <Component {...props} /> : <Shell><Component {...props} /></Shell>;
    }} />
  );
}

function NotAllowed() {
  return (
    <div className="page read">
      <Group><Empty icon="shield" title="Only admins see this page" action={<Link className="btn primary" to="/settings">Your settings</Link>}>Ask an admin, or go to your own settings.</Empty></Group>
    </div>
  );
}

// The first run: an admin with no tablet yet gets the steps to add one, with what they get
function Welcome() {
  return <AddTabletPage first />;
}

function NotFound() {
  return (
    <div className="page narrow">
      <h1>There is nothing at this address</h1>
      <p className="muted" style={{ margin: "0.5rem 0 1rem" }}>The link may be old, or the document was deleted.</p>
      <a className="btn primary" href="/documents">Go to My files</a>
    </div>
  );
}

export default function App() {
  useEffect(() => {
    apiService.checkLogin();
  }, []);
  return (
    <AuthProvider>
      <Router>
        <LiveEvents />
        <Switch>
          <Redirect exact from="/" to="/tablet" />
          {/* Tablet: its five tabs; Mods has pages of its own */}
          <Private path="/glance" bare component={Glance} />
          <Private path="/welcome" roles={["Admin"]} component={Welcome} />
          <Private exact path="/tablet" component={ToTablet} />
          <Private path="/tablet/:deviceId/mods/:page?" component={TabletMods} />
          <Private path="/mods/:page?" component={ModsMoved} />
          <Private path="/tablet/:deviceId/:section?" component={Devices} />
          <Private path="/screenshare" component={ScreenShare} />
          {/* Documents */}
          <Private path="/documents/:itemId?" component={Documents} />
          <Private path="/trash" component={Documents} />
          <Private path="/archive" component={Archive} />
          <Private path="/activity" component={Activity} />
          {/* Connections */}
          <Private path="/connections/obsidian/:page?" component={Obsidian} />
          <Private path="/connections/paprika/:page?" component={Paprika} />
          <Private path="/connections" component={Integrations} />
          {/* Settings */}
          <Private exact path="/settings" component={Settings} />
          <Private path="/settings/devices/:deviceId?" component={Devices} />
          <Private path="/settings/account" component={Account} />
          <Private path="/settings/server" roles={[Role.Admin]} component={Server} />
          <Private path="/settings/users" roles={[Role.Admin]} component={UsersPage} />
          <Private path="/settings/drawing" roles={[Role.Admin]} component={Drawing} />
          <Private path="/design" roles={[Role.Admin]} component={Design} />
          {/* older addresses */}
          <Redirect exact from="/devices/other-ways" to="/settings/devices/other-ways" />
          <Route path="/devices/:deviceId/:section?" component={DeviceMoved} />
          <Redirect from="/devices" to="/settings/devices" />
          <Redirect from="/connect" to="/settings/devices" />
          <Redirect from="/pair" to="/settings/devices" />
          <Private path="/integrations/mods/:page?" component={ModsMoved} />
          <Route path="/integrations" render={() => <Moved from="/integrations" to="/connections" />} />
          <Redirect from="/obsidian" to="/connections/obsidian" />
          <Route path="/admin" render={() => <Moved from="/admin" to="/settings/server" />} />
          <Redirect from="/account" to="/settings/account" />
          <Redirect from="/profile" to="/settings/account" />
          <Route path="/login" component={Login} />
          <Private component={NotFound} />
        </Switch>
      </Router>
      <Toasts />
      <ConfirmHost />
    </AuthProvider>
  );
}
