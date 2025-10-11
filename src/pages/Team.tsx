import { useCallback, useEffect, useState } from "react";
import { DashboardLayout } from "@/components/layout/DashboardLayout";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar";
import { Badge } from "@/components/ui/badge";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import { Users } from "lucide-react";
import { getErrorMessage } from "@/lib/utils";

interface Profile {
  id: string;
  email: string;
  full_name: string | null;
  username: string | null;
  role: string | null;
  role_code: string | null;
  avatar_url: string | null;
}

interface ProjectMember {
  user_id: string;
  role: string;
  project_id: string;
  profiles: Profile;
}

const Team = () => {
  const { toast } = useToast();
  const [members, setMembers] = useState<ProjectMember[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [canViewAllUsers, setCanViewAllUsers] = useState(false);

  const fetchTeamMembers = useCallback(async () => {
    setIsLoading(true);
    try {
      const { data: { user } } = await supabase.auth.getUser();
      if (!user) throw new Error("No user found");

      const { data: currentProfile, error: currentProfileError } = await supabase
        .from("profiles")
        .select("role, role_code")
        .eq("id", user.id)
        .maybeSingle();

      if (currentProfileError) throw currentProfileError;

      const hasFoundationAccess = [currentProfile?.role, currentProfile?.role_code]
        .filter((value): value is string => Boolean(value))
        .some((value) => value.toLowerCase() === "fdn");

      let combinedData: ProjectMember[] = [];

      if (hasFoundationAccess) {
        const { data: allProfiles, error: allProfilesError } = await supabase
          .from("profiles")
          .select("id, email, full_name, username, role, role_code, avatar_url");

        if (allProfilesError) throw allProfilesError;

        combinedData = (allProfiles || []).map((profile) => ({
          user_id: profile.id,
          role: profile.role || profile.role_code || "member",
          project_id: "",
          profiles: profile,
        }));
      } else {
        // Fetch unique user IDs from project members
        const { data: memberData, error: memberError } = await supabase
          .from("project_members")
          .select("user_id, role");

        if (memberError) throw memberError;

        const uniqueUserIds = [...new Set(memberData?.map((m) => m.user_id) || [])];

        if (uniqueUserIds.length > 0) {
          const { data: profileData, error: profileError } = await supabase
            .from("profiles")
            .select("id, email, full_name, username, role, role_code, avatar_url")
            .in("id", uniqueUserIds);

          if (profileError) throw profileError;

          combinedData = uniqueUserIds.map((userId) => {
            const profile = profileData?.find((p) => p.id === userId);
            const member = memberData?.find((m) => m.user_id === userId);

            const fallbackProfile: Profile = {
              id: userId,
              email: "Unknown",
              full_name: null,
              username: null,
              role: null,
              role_code: null,
              avatar_url: null,
            };

            return {
              user_id: userId,
              role: member?.role || "member",
              project_id: "",
              profiles: profile || fallbackProfile,
            };
          });
        }
      }

      setMembers(combinedData);
      setCanViewAllUsers(hasFoundationAccess);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    } finally {
      setIsLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void fetchTeamMembers();
  }, [fetchTeamMembers]);

  const getInitials = (name: string | null, email: string, username: string | null) => {
    if (name) {
      return name.split(" ").map(n => n[0]).join("").toUpperCase().slice(0, 2);
    }
    if (username) {
      return username.slice(0, 2).toUpperCase();
    }
    return email.slice(0, 2).toUpperCase();
  };

  const getRoleBadgeVariant = (role: string) => {
    const normalizedRole = role.toLowerCase();

    switch (normalizedRole) {
      case "admin":
      case "fdn":
        return "default";
      case "member":
        return "secondary";
      default:
        return "outline";
    }
  };

  return (
    <DashboardLayout>
      <div className="space-y-6">
        <div>
          <h1 className="text-3xl font-bold glow-text">Team</h1>
          <p className="text-muted-foreground">Manage your team members</p>
          {canViewAllUsers && (
            <p className="text-sm text-primary mt-2">
              You have foundation access and can view every user in the workspace.
            </p>
          )}
        </div>

        {isLoading ? (
          <div className="flex items-center justify-center py-12">
            <div className="animate-spin rounded-full h-12 w-12 border-b-2 border-primary"></div>
          </div>
        ) : members.length === 0 ? (
          <Card className="glass">
            <CardContent className="py-12 text-center">
              <Users className="h-12 w-12 mx-auto mb-4 text-muted-foreground" />
              <p className="text-muted-foreground">No team members found</p>
              <p className="text-sm text-muted-foreground mt-2">
                Team members will appear here once they join projects
              </p>
            </CardContent>
          </Card>
        ) : (
          <div className="grid gap-4 md:grid-cols-2 lg:grid-cols-3">
            {members.map((member) => (
              <Card key={member.user_id} className="glass">
                <CardHeader>
                  <div className="flex items-center gap-4">
                    <Avatar className="h-12 w-12">
                      <AvatarImage src={member.profiles.avatar_url || ""} />
                      <AvatarFallback className="bg-primary/10 text-primary">
                        {getInitials(member.profiles.full_name, member.profiles.email, member.profiles.username)}
                      </AvatarFallback>
                    </Avatar>
                    <div className="flex-1 min-w-0">
                      <CardTitle className="text-base truncate">
                        {member.profiles.full_name || member.profiles.username || "No Name"}
                      </CardTitle>
                      <p className="text-sm text-muted-foreground truncate">
                        {member.profiles.username ? `@${member.profiles.username}` : member.profiles.email}
                      </p>
                      {member.profiles.role && (
                        <p className="text-xs text-muted-foreground truncate">
                          {member.profiles.role}
                        </p>
                      )}
                    </div>
                  </div>
                </CardHeader>
                <CardContent>
                  <Badge variant={getRoleBadgeVariant(member.role)}>
                    {member.role}
                  </Badge>
                </CardContent>
              </Card>
            ))}
          </div>
        )}
      </div>
    </DashboardLayout>
  );
};

export default Team;
