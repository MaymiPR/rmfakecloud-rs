// Settings > Users: each person has their own documents and tablets. The page is as wide as the others with a table,
// so an email has the room to show whole.
import { BackLink, PageHead } from "../../ui/kit";
import { Users } from "./Users";

export default function UsersPage() {
  return (
    <div className="page">
      <BackLink to="/settings">Settings</BackLink>
      <PageHead title="Users" lead="Each person has their own documents and tablets." />
      <Users />
    </div>
  );
}
