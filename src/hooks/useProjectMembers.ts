import { useQuery } from "@tanstack/react-query";
import { supabase } from "@/integrations/supabase/client";

export interface ProjectMemberProfile {
  id: string;
  full_name: string | null;
  username: string | null;
  avatar_url: string | null;
}

export interface ProjectMember {
  id: string;
  project_id: string;
  user_id: string;
  role: string;
  joined_at: string;
  profiles: ProjectMemberProfile | null;
}

const fetchProjectMembers = async (projectId: string): Promise<ProjectMember[]> => {
  const { data, error } = await supabase
    .from("project_members")
    .select("id, project_id, user_id, role, joined_at")
    .eq("project_id", projectId);

  if (error) throw error;

  const members = data ?? [];

  if (members.length === 0) {
    return [];
  }

  const userIds = members.map((member) => member.user_id);

  const { data: profilesData, error: profilesError } = await supabase
    .from("profiles")
    .select("id, full_name, username, avatar_url")
    .in("id", userIds);

  if (profilesError) throw profilesError;

  const profilesMap = new Map(
    (profilesData ?? []).map((profile) => [profile.id, profile])
  );

  return members.map((member) => ({
    ...member,
    profiles: profilesMap.get(member.user_id) ?? null,
  }));
};

export const useProjectMembers = (projectId?: string | null) =>
  useQuery<ProjectMember[]>({
    queryKey: ["projects", projectId, "members"],
    queryFn: () => fetchProjectMembers(projectId!),
    enabled: Boolean(projectId),
    staleTime: 1000 * 60,
    placeholderData: [],
  });
