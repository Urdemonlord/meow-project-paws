import { useQuery } from "@tanstack/react-query";
import { supabase } from "@/integrations/supabase/client";

export interface RecentProject {
  id: string;
  name: string;
  status: string;
  deadline: string | null;
}

const fetchRecentProjects = async (): Promise<RecentProject[]> => {
  const { data, error } = await supabase
    .from("projects")
    .select("id, name, status, deadline")
    .order("created_at", { ascending: false })
    .limit(5);

  if (error) throw error;

  return data || [];
};

export const useRecentProjects = () =>
  useQuery<RecentProject[]>({
    queryKey: ["projects", "recent"],
    queryFn: fetchRecentProjects,
    placeholderData: [],
    staleTime: 1000 * 60,
  });
