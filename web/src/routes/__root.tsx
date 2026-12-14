import { createRootRoute, Link, Outlet } from "@tanstack/react-router";
export const Route = createRootRoute({ component: Shell });
function Shell() {
  return (
    <>
      <header>
        <div>
          <strong>
            <svg viewBox="0 0 40 40" aria-hidden="true">
              <rect width="40" height="40" rx="12" fill="#86ebc0" />
              <path fill="#101820" d="M10 10h4v20h-4zm9 0 14 10-14 10z" />
            </svg>
            MyMedia
          </strong>
          <nav>
            <Link to="/" activeOptions={{ exact: true }}>
              概览
            </Link>
            <Link to="/setup">媒体库</Link>
            <Link to="/tasks">任务</Link>
          </nav>
        </div>
      </header>
      <Outlet />
    </>
  );
}
